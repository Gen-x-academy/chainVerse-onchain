#![no_std]
#![allow(clippy::too_many_arguments)]

//! CAREER-118: privacy-minimized Career service-level objectives and indicators.
//!
//! Authorized tenant recorders submit operational observations (latency,
//! availability, job delay, search freshness, notification success, calendar
//! sync, verification, settlement). The contract stores bounded daily
//! aggregates and optional per-tenant objectives. No resumes, application
//! answers, identity evidence, accommodations, interview notes, or private
//! financial documents are accepted or emitted.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const VERSION: u32 = 1;
const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;
const INSTANCE_MIN_TTL: u32 = 3_110_400;
const INSTANCE_MAX_TTL: u32 = 6_220_800;
const MAX_SAMPLES_PER_DAY: u32 = 10_000;
const MAX_DURATION_SECONDS: u64 = 7_776_000;
const SECONDS_PER_DAY: u64 = 86_400;
const BPS_DENOMINATOR: u64 = 10_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    EmptyReference = 4,
    InvalidTimestamp = 5,
    MeasurementTooLong = 6,
    DuplicateSample = 7,
    DailyLimitReached = 8,
    InvalidObjective = 9,
    Stale = 10,
    NotFound = 11,
    Expired = 12,
    Overflow = 13,
}

/// Indicators instrumented for the Career Launchpad and Talent Marketplace.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum SliMetric {
    Latency = 1,
    Availability = 2,
    JobDelay = 3,
    SearchFreshness = 4,
    NotificationSuccess = 5,
    CalendarSync = 6,
    Verification = 7,
    Settlement = 8,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectiveInput {
    /// Maximum observed duration for the indicator; 0 means no duration limit.
    pub max_duration_seconds: u64,
    /// Minimum success rate in basis points (0..=10_000).
    pub min_success_bps: u32,
    /// UTC second when the objective stops applying; 0 means no expiry.
    pub expires_at: u64,
    pub reason_hash: BytesN<32>,
    /// 0 when creating; current version when updating.
    pub expected_version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Objective {
    pub tenant_id: BytesN<32>,
    pub metric: SliMetric,
    pub max_duration_seconds: u64,
    pub min_success_bps: u32,
    pub expires_at: u64,
    pub version: u32,
    pub updated_by: Address,
    pub reason_hash: BytesN<32>,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SliAggregate {
    pub tenant_id: BytesN<32>,
    pub metric: SliMetric,
    pub day: u64,
    pub sample_count: u32,
    pub success_count: u32,
    pub failure_count: u32,
    pub duration_total_seconds: u64,
    pub duration_max_seconds: u64,
    pub version: u32,
    pub updated_at: u64,
    pub last_actor: Address,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SloEvaluation {
    pub tenant_id: BytesN<32>,
    pub metric: SliMetric,
    pub day: u64,
    pub objective_version: u32,
    pub sample_count: u32,
    pub failure_count: u32,
    pub expired: bool,
    pub met: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SampleMarker {
    pub actor: Address,
    pub observed_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Recorder(BytesN<32>, Address),
    Objective(BytesN<32>, SliMetric),
    Aggregate(BytesN<32>, SliMetric, u64),
    Sample(BytesN<32>, SliMetric, u64, BytesN<32>),
    DailyCount(BytesN<32>, u64),
}

#[contract]
pub struct CareerSli;

#[contractimpl]
impl CareerSli {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        extend_instance(&env);
        env.events().publish((symbol_short!("SLIINIT"),), (admin, VERSION));
        Ok(())
    }

    pub fn version(_env: Env) -> u32 {
        VERSION
    }

    /// Admin grants or revokes a tenant-scoped recorder. Nobody is a recorder
    /// by default.
    pub fn set_recorder(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        recorder: Address,
        active: bool,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &admin)?;
        if tenant_id == Self::zero_hash(&env) {
            return Err(ContractError::EmptyReference);
        }
        let key = DataKey::Recorder(tenant_id.clone(), recorder.clone());
        if active {
            env.storage().persistent().set(&key, &true);
            extend_persistent(&env, &key);
        } else {
            env.storage().persistent().remove(&key);
        }
        env.events().publish(
            (symbol_short!("SLIROLE"),),
            (tenant_id, recorder, active),
        );
        Ok(())
    }

    pub fn is_recorder(env: Env, tenant_id: BytesN<32>, account: Address) -> bool {
        let key = DataKey::Recorder(tenant_id, account);
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if active {
            extend_persistent(&env, &key);
        }
        active
    }

    /// Create or update a tenant-scoped objective with optimistic concurrency.
    /// A retry with the previous version and identical payload returns the
    /// stored version without a second version bump or event.
    pub fn set_objective(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        metric: SliMetric,
        input: ObjectiveInput,
    ) -> Result<u32, ContractError> {
        Self::require_admin(&env, &actor)?;
        if tenant_id == Self::zero_hash(&env) {
            return Err(ContractError::EmptyReference);
        }
        if input.max_duration_seconds > MAX_DURATION_SECONDS
            || input.min_success_bps > BPS_DENOMINATOR as u32
        {
            return Err(ContractError::InvalidObjective);
        }
        let now = env.ledger().timestamp();
        if input.expires_at != 0 && input.expires_at <= now {
            return Err(ContractError::InvalidObjective);
        }
        let key = DataKey::Objective(tenant_id.clone(), metric);
        let existing: Option<Objective> = env.storage().persistent().get(&key);
        let current = existing.as_ref().map(|o| o.version).unwrap_or(0);
        if let Some(obj) = &existing {
            if obj.max_duration_seconds == input.max_duration_seconds
                && obj.min_success_bps == input.min_success_bps
                && obj.expires_at == input.expires_at
                && obj.reason_hash == input.reason_hash
                && input.expected_version.saturating_add(1) == obj.version
                && obj.updated_by == actor
            {
                extend_persistent(&env, &key);
                return Ok(obj.version);
            }
        }
        if input.expected_version != current {
            return Err(ContractError::Stale);
        }
        let version = current.checked_add(1).ok_or(ContractError::Overflow)?;
        let objective = Objective {
            tenant_id: tenant_id.clone(),
            metric,
            max_duration_seconds: input.max_duration_seconds,
            min_success_bps: input.min_success_bps,
            expires_at: input.expires_at,
            version,
            updated_by: actor.clone(),
            reason_hash: input.reason_hash,
            updated_at: now,
        };
        env.storage().persistent().set(&key, &objective);
        extend_persistent(&env, &key);
        env.events().publish(
            (symbol_short!("SLIOBJ"), tenant_id, metric),
            (actor, version, now),
        );
        Ok(version)
    }

    /// Record one trusted operational sample. `sample_id` is an opaque
    /// correlation commitment used only for deduplication.
    pub fn record_sample(
        env: Env,
        recorder: Address,
        tenant_id: BytesN<32>,
        metric: SliMetric,
        sample_id: BytesN<32>,
        started_at: u64,
        observed_at: u64,
        succeeded: bool,
    ) -> Result<SliAggregate, ContractError> {
        Self::require_recorder(&env, &recorder, &tenant_id)?;
        if tenant_id == Self::zero_hash(&env) || sample_id == Self::zero_hash(&env) {
            return Err(ContractError::EmptyReference);
        }
        let now = env.ledger().timestamp();
        if started_at > observed_at || observed_at > now {
            return Err(ContractError::InvalidTimestamp);
        }
        let duration = observed_at
            .checked_sub(started_at)
            .ok_or(ContractError::InvalidTimestamp)?;
        if duration > MAX_DURATION_SECONDS {
            return Err(ContractError::MeasurementTooLong);
        }
        let day = observed_at / SECONDS_PER_DAY;
        let sample_key = DataKey::Sample(
            tenant_id.clone(),
            metric,
            day,
            sample_id.clone(),
        );
        if env.storage().persistent().has(&sample_key) {
            return Err(ContractError::DuplicateSample);
        }
        let daily_key = DataKey::DailyCount(tenant_id.clone(), day);
        let daily_count: u32 = env.storage().persistent().get(&daily_key).unwrap_or(0);
        if daily_count >= MAX_SAMPLES_PER_DAY {
            return Err(ContractError::DailyLimitReached);
        }
        let aggregate_key = DataKey::Aggregate(tenant_id.clone(), metric, day);
        let mut aggregate: SliAggregate = env
            .storage()
            .persistent()
            .get(&aggregate_key)
            .unwrap_or(SliAggregate {
                tenant_id: tenant_id.clone(),
                metric,
                day,
                sample_count: 0,
                success_count: 0,
                failure_count: 0,
                duration_total_seconds: 0,
                duration_max_seconds: 0,
                version: 0,
                updated_at: 0,
                last_actor: recorder.clone(),
            });
        aggregate.sample_count = aggregate
            .sample_count
            .checked_add(1)
            .ok_or(ContractError::Overflow)?;
        if succeeded {
            aggregate.success_count = aggregate
                .success_count
                .checked_add(1)
                .ok_or(ContractError::Overflow)?;
        } else {
            aggregate.failure_count = aggregate
                .failure_count
                .checked_add(1)
                .ok_or(ContractError::Overflow)?;
        }
        aggregate.duration_total_seconds = aggregate
            .duration_total_seconds
            .checked_add(duration)
            .ok_or(ContractError::Overflow)?;
        aggregate.duration_max_seconds = aggregate.duration_max_seconds.max(duration);
        aggregate.version = aggregate
            .version
            .checked_add(1)
            .ok_or(ContractError::Overflow)?;
        aggregate.updated_at = now;
        aggregate.last_actor = recorder.clone();

        let marker = SampleMarker {
            actor: recorder.clone(),
            observed_at,
        };
        env.storage().persistent().set(&sample_key, &marker);
        extend_persistent(&env, &sample_key);
        env.storage().persistent().set(&aggregate_key, &aggregate);
        extend_persistent(&env, &aggregate_key);
        env.storage()
            .persistent()
            .set(&daily_key, &(daily_count + 1));
        extend_persistent(&env, &daily_key);

        env.events().publish(
            (symbol_short!("SLIUPD"), tenant_id, metric, day),
            (aggregate.version, succeeded, recorder),
        );
        Ok(aggregate)
    }

    pub fn get_objective(
        env: Env,
        tenant_id: BytesN<32>,
        metric: SliMetric,
    ) -> Result<Objective, ContractError> {
        let key = DataKey::Objective(tenant_id, metric);
        let objective: Objective = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        extend_persistent(&env, &key);
        Ok(objective)
    }

    pub fn get_aggregate(
        env: Env,
        tenant_id: BytesN<32>,
        metric: SliMetric,
        day: u64,
    ) -> Result<SliAggregate, ContractError> {
        let key = DataKey::Aggregate(tenant_id, metric, day);
        let aggregate: SliAggregate = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        extend_persistent(&env, &key);
        Ok(aggregate)
    }

    /// Evaluate the day's aggregate against the tenant objective.
    pub fn evaluate(
        env: Env,
        tenant_id: BytesN<32>,
        metric: SliMetric,
        day: u64,
    ) -> Result<SloEvaluation, ContractError> {
        let objective: Objective = env
            .storage()
            .persistent()
            .get(&DataKey::Objective(tenant_id.clone(), metric))
            .ok_or(ContractError::NotFound)?;
        let aggregate: SliAggregate = env
            .storage()
            .persistent()
            .get(&DataKey::Aggregate(tenant_id.clone(), metric, day))
            .ok_or(ContractError::NotFound)?;
        let now = env.ledger().timestamp();
        let expired = objective.expires_at != 0 && now >= objective.expires_at;
        let duration_ok = objective.max_duration_seconds == 0
            || aggregate.duration_max_seconds <= objective.max_duration_seconds;
        let success_ok = aggregate.sample_count > 0
            && (aggregate.success_count as u64) * BPS_DENOMINATOR
                >= (aggregate.sample_count as u64) * (objective.min_success_bps as u64);
        Ok(SloEvaluation {
            tenant_id,
            metric,
            day,
            objective_version: objective.version,
            sample_count: aggregate.sample_count,
            failure_count: aggregate.failure_count,
            expired,
            met: !expired && duration_ok && success_ok,
        })
    }

    fn require_admin(env: &Env, caller: &Address) -> Result<(), ContractError> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(ContractError::NotInitialized)?;
        if admin != *caller {
            return Err(ContractError::Unauthorized);
        }
        caller.require_auth();
        extend_instance(env);
        Ok(())
    }

    fn require_recorder(
        env: &Env,
        caller: &Address,
        tenant_id: &BytesN<32>,
    ) -> Result<(), ContractError> {
        if !env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::NotInitialized);
        }
        let key = DataKey::Recorder(tenant_id.clone(), caller.clone());
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if !active {
            return Err(ContractError::Unauthorized);
        }
        caller.require_auth();
        extend_persistent(env, &key);
        extend_instance(env);
        Ok(())
    }

    fn zero_hash(env: &Env) -> BytesN<32> {
        BytesN::from_array(env, &[0u8; 32])
    }
}

fn extend_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(INSTANCE_MIN_TTL, INSTANCE_MAX_TTL);
}

fn extend_persistent(env: &Env, key: &DataKey) {
    env.storage()
        .persistent()
        .extend_ttl(key, RECORD_MIN_TTL, RECORD_MAX_TTL);
}

#[cfg(test)]
mod tests;
