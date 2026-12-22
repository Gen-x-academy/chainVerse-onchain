#![no_std]
#![allow(clippy::too_many_arguments)]

//! CAREER-118: Career service-level objectives — privacy-minimized on-chain
//! SLI aggregates for the Career Launchpad and Talent Marketplace.
//!
//! An authorized recorder attests to operation timestamps and outcomes derived
//! from Career domain events and external provider acknowledgements.  The
//! contract validates each sample and maintains daily per-scope aggregates.
//!
//! ## Privacy guarantee
//! No resume, application answer, identity evidence, accommodation request,
//! interview note, private financial document, candidate/employer PII, or
//! correlation token is stored.  `scope_id` and `sample_id` must be
//! high-entropy opaque 32-byte commitments; callers must NOT use personally
//! identifiable values as keys.
//!
//! ## Metrics instrumented (CAREER-118 scope)
//! | `SliMetric` | Measured dimension |
//! |---|---|
//! | `OperationLatency`      | End-to-end latency + error rate for general Career API calls |
//! | `Availability`          | Availability probe: succeeded/failed health ticks |
//! | `JobIndexDelay`         | Age from job-post creation to search-index visibility |
//! | `SearchFreshness`       | Lag from indexing event to query returning the posting |
//! | `NotificationSuccess`   | Lag from notification enqueue to provider acknowledgement |
//! | `CalendarSync`          | Lag from calendar-change event to sync confirmation |
//! | `VerificationLatency`   | Time from credential/document verification request to outcome |
//! | `SettlementLatency`     | Time from payment-intent open to on-chain settlement finality |
//!
//! ## Concurrency / replay safety
//! `sample_id` is stored per (scope, metric, day, sample_id) so duplicate
//! submissions from retrying observers are rejected with `DuplicateSample`.
//!
//! ## Authorization
//! Deny-by-default.  Only the `recorder` address may write samples; only the
//! `admin` may change the recorder.  `require_auth` is called for every mutating
//! operation before any state is read.
//!
//! ## Storage bounds and TTL
//! * Persistent records: min 36 days / max 72 days (ledger approximations).
//! * Instance state: same window.
//! * Global daily sample cap: `MAX_GLOBAL_SAMPLES_PER_DAY` (100 000).
//! * Per-scope daily sample cap: `MAX_SAMPLES_PER_DAY` (50 000).

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

#[cfg(test)]
mod tests;

// ── TTL constants (in ledgers; Stellar closes ~1 ledger per 5 s) ──────────
/// ~36 days at 5 s/ledger.
const RECORD_MIN_TTL: u32 = 3_110_400;
/// ~72 days.
const RECORD_MAX_TTL: u32 = 6_220_800;
/// ~36 days.
const INSTANCE_MIN_TTL: u32 = 3_110_400;
/// ~72 days.
const INSTANCE_MAX_TTL: u32 = 6_220_800;

// ── Rate / size bounds ─────────────────────────────────────────────────────
/// Reject any single measurement longer than 90 days (data error).
const MAX_MEASUREMENT_SECONDS: u64 = 7_776_000;
/// Per-scope daily sample ceiling.
const MAX_SAMPLES_PER_DAY: u32 = 50_000;
/// Cross-scope global daily sample ceiling.
const MAX_GLOBAL_SAMPLES_PER_DAY: u32 = 100_000;
/// UTC seconds in one day.
const SECONDS_PER_DAY: u64 = 86_400;

// ─────────────────────────────────────────────────────────────────────────────
// Error enum
// ─────────────────────────────────────────────────────────────────────────────

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// Contract has not been initialized.
    NotInitialized = 1,
    /// `initialize` has already been called.
    AlreadyInitialized = 2,
    /// Caller is not the admin.
    NotAdmin = 3,
    /// Caller is not the authorized recorder.
    NotRecorder = 4,
    /// `scope_id` or `sample_id` is the all-zero sentinel.
    EmptyReference = 5,
    /// `started_at > observed_at`, or `observed_at > now`.
    InvalidTimestamp = 6,
    /// Duration exceeds `MAX_MEASUREMENT_SECONDS`.
    MeasurementTooLong = 7,
    /// Non-zero amounts on a non-settlement metric, or negative amounts on
    /// `SettlementLatency`.
    InvalidAmounts = 8,
    /// A sample with the same (scope, metric, day, sample_id) already exists.
    DuplicateSample = 9,
    /// Per-scope or global daily sample cap reached.
    DailyLimitReached = 10,
    /// Arithmetic overflow in aggregate accumulation.
    Overflow = 11,
    /// No aggregate exists for the requested (scope, metric, day).
    MetricsNotFound = 12,
}

// ─────────────────────────────────────────────────────────────────────────────
// Domain types
// ─────────────────────────────────────────────────────────────────────────────

/// Which Career SLO dimension a sample belongs to.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SliMetric {
    /// End-to-end latency and error rate for general Career API operations.
    OperationLatency = 1,
    /// Availability probe: each sample is a succeeded/failed health tick.
    Availability = 2,
    /// Age from job-post creation event to search-index visibility confirmation.
    JobIndexDelay = 3,
    /// Lag from indexing event to a query returning the job posting.
    SearchFreshness = 4,
    /// Lag from notification enqueue to provider delivery acknowledgement.
    NotificationSuccess = 5,
    /// Lag from calendar-change event to calendar-sync confirmation.
    CalendarSync = 6,
    /// Time from credential or document verification request to final outcome.
    VerificationLatency = 7,
    /// Time from payment-intent open to on-chain settlement finality.
    SettlementLatency = 8,
}

/// Daily aggregate for one scope and metric.
///
/// Only statistical summaries are stored; no participant identifiers, amounts
/// of private transactions, or correlation tokens appear here.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SliAggregate {
    /// Opaque 32-byte scope commitment (e.g. `sha256("career-offers")`).
    pub scope_id: BytesN<32>,
    pub metric: SliMetric,
    /// UTC day number: `ledger_timestamp / 86_400`.
    pub day: u64,
    /// Total samples ingested for this (scope, metric, day).
    pub sample_count: u32,
    /// Samples for which `succeeded == false`.
    pub failure_count: u32,
    /// Sum of all `(observed_at - started_at)` durations in seconds.
    pub duration_total_seconds: u64,
    /// Maximum single-sample duration observed.
    pub duration_max_seconds: u64,
    /// For `SettlementLatency`: number of reconciliation observations.
    pub settlement_count: u32,
    /// For `SettlementLatency`: signed sum of `actual_amount - expected_amount`
    /// in token base units.  Zero for all other metrics.
    pub net_drift_total: i128,
    /// For `SettlementLatency`: sum of `|actual_amount - expected_amount|`.
    pub absolute_drift_total: i128,
    /// For `SettlementLatency`: largest single absolute drift.
    pub absolute_drift_max: i128,
    /// Ledger timestamp of the most recent update.
    pub updated_at: u64,
}

// ─────────────────────────────────────────────────────────────────────────────
// Storage keys
// ─────────────────────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    Recorder,
    /// Daily aggregate: (scope_id, metric, day) → SliAggregate.
    Aggregate(BytesN<32>, SliMetric, u64),
    /// Deduplication sentinel: (scope_id, metric, day, sample_id) → bool.
    Sample(BytesN<32>, SliMetric, u64, BytesN<32>),
    /// Global cross-scope daily sample count: day → u32.
    DailyGlobalCount(u64),
}

// ─────────────────────────────────────────────────────────────────────────────
// Contract
// ─────────────────────────────────────────────────────────────────────────────

#[contract]
pub struct CareerSliContract;

#[contractimpl]
impl CareerSliContract {
    // ── Admin lifecycle ───────────────────────────────────────────────────

    /// Initialize the contract with a governance admin and a trusted recorder.
    ///
    /// `admin` is the account that may later rotate the recorder.
    /// `recorder` is the backend service that submits SLI observations.
    /// Both are require_auth'd; neither identity is published in events.
    pub fn initialize(env: Env, admin: Address, recorder: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Recorder, &recorder);
        Self::extend_instance_ttl(&env);
        Ok(())
    }

    /// Rotate the recorder without changing the admin.
    ///
    /// Publishes a `SLIREC` event so indexers can track recorder changes.
    /// The new recorder address is in the event topic; no PII is emitted.
    pub fn set_recorder(env: Env, admin: Address, recorder: Address) -> Result<(), Error> {
        Self::require_admin(&env, &admin)?;
        env.storage().instance().set(&DataKey::Recorder, &recorder);
        Self::extend_instance_ttl(&env);
        // Event: ("SLIREC",) → new_recorder
        env.events().publish((symbol_short!("SLIREC"),), recorder);
        Ok(())
    }

    // ── Observation ───────────────────────────────────────────────────────

    /// Submit one trusted SLI observation.
    ///
    /// ### Parameters
    /// - `recorder`:        must equal the stored recorder address.
    /// - `scope_id`:        32-byte opaque commitment identifying the Career
    ///                      sub-system being measured (not a user identifier).
    /// - `metric`:          which SLO dimension this sample belongs to.
    /// - `sample_id`:       high-entropy correlation commitment used **only**
    ///                      for deduplication.  Must not be a PII value.
    /// - `started_at`:      ledger-timestamp in seconds when the operation began.
    /// - `observed_at`:     ledger-timestamp in seconds when the outcome was
    ///                      observed.  Must be `>= started_at` and `<= now`.
    /// - `succeeded`:       whether the operation met its SLO threshold.
    /// - `expected_amount`: for `SettlementLatency` only — expected settlement
    ///                      amount in token base units (non-negative).  Pass 0
    ///                      for all other metrics.
    /// - `actual_amount`:   for `SettlementLatency` only — observed settlement
    ///                      amount in token base units (non-negative).  Pass 0
    ///                      for all other metrics.
    ///
    /// ### Returns
    /// The updated daily aggregate for `(scope_id, metric, day)`.
    ///
    /// ### Events
    /// `("SLIUPD", scope_id, metric, day)` → `SliAggregate`
    pub fn record_sample(
        env: Env,
        recorder: Address,
        scope_id: BytesN<32>,
        metric: SliMetric,
        sample_id: BytesN<32>,
        started_at: u64,
        observed_at: u64,
        succeeded: bool,
        expected_amount: i128,
        actual_amount: i128,
    ) -> Result<SliAggregate, Error> {
        // ── Authorization (deny-by-default) ───────────────────────────────
        Self::require_recorder(&env, &recorder)?;

        // ── Input validation ──────────────────────────────────────────────
        let zero = BytesN::from_array(&env, &[0u8; 32]);
        if scope_id == zero || sample_id == zero {
            return Err(Error::EmptyReference);
        }

        let now = env.ledger().timestamp();
        if started_at > observed_at || observed_at > now {
            return Err(Error::InvalidTimestamp);
        }
        let duration = observed_at
            .checked_sub(started_at)
            .ok_or(Error::InvalidTimestamp)?;
        if duration > MAX_MEASUREMENT_SECONDS {
            return Err(Error::MeasurementTooLong);
        }

        // Amount fields are only meaningful for SettlementLatency.
        let (net_drift, absolute_drift) = match metric {
            SliMetric::SettlementLatency => {
                if expected_amount < 0 || actual_amount < 0 {
                    return Err(Error::InvalidAmounts);
                }
                let net = actual_amount
                    .checked_sub(expected_amount)
                    .ok_or(Error::Overflow)?;
                let absolute = net.checked_abs().ok_or(Error::Overflow)?;
                (net, absolute)
            }
            _ => {
                if expected_amount != 0 || actual_amount != 0 {
                    return Err(Error::InvalidAmounts);
                }
                (0_i128, 0_i128)
            }
        };

        // ── Deduplication ─────────────────────────────────────────────────
        let day = observed_at / SECONDS_PER_DAY;
        let sample_key = DataKey::Sample(scope_id.clone(), metric, day, sample_id);
        if env.storage().persistent().has(&sample_key) {
            return Err(Error::DuplicateSample);
        }

        // ── Rate limiting ─────────────────────────────────────────────────
        let agg_key = DataKey::Aggregate(scope_id.clone(), metric, day);
        let mut agg: SliAggregate = env
            .storage()
            .persistent()
            .get(&agg_key)
            .unwrap_or(SliAggregate {
                scope_id: scope_id.clone(),
                metric,
                day,
                sample_count: 0,
                failure_count: 0,
                duration_total_seconds: 0,
                duration_max_seconds: 0,
                settlement_count: 0,
                net_drift_total: 0,
                absolute_drift_total: 0,
                absolute_drift_max: 0,
                updated_at: 0,
            });

        if agg.sample_count >= MAX_SAMPLES_PER_DAY {
            return Err(Error::DailyLimitReached);
        }

        let global_key = DataKey::DailyGlobalCount(day);
        let global_count: u32 = env
            .storage()
            .persistent()
            .get(&global_key)
            .unwrap_or(0_u32);
        if global_count >= MAX_GLOBAL_SAMPLES_PER_DAY {
            return Err(Error::DailyLimitReached);
        }

        // ── Accumulate ────────────────────────────────────────────────────
        let next_global = global_count.checked_add(1).ok_or(Error::Overflow)?;

        agg.sample_count = agg.sample_count.checked_add(1).ok_or(Error::Overflow)?;
        if !succeeded {
            agg.failure_count = agg.failure_count.checked_add(1).ok_or(Error::Overflow)?;
        }
        agg.duration_total_seconds = agg
            .duration_total_seconds
            .checked_add(duration)
            .ok_or(Error::Overflow)?;
        agg.duration_max_seconds = agg.duration_max_seconds.max(duration);

        if metric == SliMetric::SettlementLatency {
            agg.settlement_count = agg.settlement_count.checked_add(1).ok_or(Error::Overflow)?;
            agg.net_drift_total = agg
                .net_drift_total
                .checked_add(net_drift)
                .ok_or(Error::Overflow)?;
            agg.absolute_drift_total = agg
                .absolute_drift_total
                .checked_add(absolute_drift)
                .ok_or(Error::Overflow)?;
            agg.absolute_drift_max = agg.absolute_drift_max.max(absolute_drift);
        }
        agg.updated_at = now;

        // ── Persist ───────────────────────────────────────────────────────
        env.storage().persistent().set(&sample_key, &true);
        env.storage()
            .persistent()
            .extend_ttl(&sample_key, RECORD_MIN_TTL, RECORD_MAX_TTL);

        env.storage().persistent().set(&agg_key, &agg);
        env.storage()
            .persistent()
            .extend_ttl(&agg_key, RECORD_MIN_TTL, RECORD_MAX_TTL);

        env.storage().persistent().set(&global_key, &next_global);
        env.storage()
            .persistent()
            .extend_ttl(&global_key, RECORD_MIN_TTL, RECORD_MAX_TTL);

        Self::extend_instance_ttl(&env);

        // ── Event ─────────────────────────────────────────────────────────
        // Topics: short symbol + scope_id + metric + day.
        // Payload: the updated aggregate (no PII).
        env.events().publish(
            (symbol_short!("SLIUPD"), scope_id, metric, day),
            agg.clone(),
        );

        Ok(agg)
    }

    // ── Queries ───────────────────────────────────────────────────────────

    /// Return the daily aggregate for a (scope_id, metric, day) triple.
    ///
    /// `day` is `unix_timestamp / 86_400`.  Returns `MetricsNotFound` if no
    /// sample has been recorded for that combination yet.
    pub fn get_aggregate(
        env: Env,
        scope_id: BytesN<32>,
        metric: SliMetric,
        day: u64,
    ) -> Result<SliAggregate, Error> {
        let key = DataKey::Aggregate(scope_id, metric, day);
        let agg: SliAggregate = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::MetricsNotFound)?;
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Self::extend_instance_ttl(&env);
        Ok(agg)
    }

    // ── Internal helpers ──────────────────────────────────────────────────

    fn require_admin(env: &Env, caller: &Address) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        if admin != *caller {
            return Err(Error::NotAdmin);
        }
        caller.require_auth();
        Ok(())
    }

    fn require_recorder(env: &Env, caller: &Address) -> Result<(), Error> {
        let recorder: Address = env
            .storage()
            .instance()
            .get(&DataKey::Recorder)
            .ok_or(Error::NotInitialized)?;
        if recorder != *caller {
            return Err(Error::NotRecorder);
        }
        caller.require_auth();
        Ok(())
    }

    fn extend_instance_ttl(env: &Env) {
        env.storage()
            .instance()
            .extend_ttl(INSTANCE_MIN_TTL, INSTANCE_MAX_TTL);
    }
}
