extern crate std;

use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    Address, BytesN, Env,
};

use crate::{CareerSliContract, CareerSliContractClient, Error, SliMetric};

// ─────────────────────────────────────────────────────────────────────────────
// Test helpers
// ─────────────────────────────────────────────────────────────────────────────

fn setup() -> (
    Env,
    Address, // admin
    Address, // recorder
    CareerSliContractClient<'static>,
) {
    let env = Env::default();
    env.mock_all_auths();
    // Ledger timestamp > 0 so "observed_at <= now" checks pass.
    env.ledger().set_timestamp(1_000);
    let contract_id = env.register(CareerSliContract, ());
    let client = CareerSliContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let recorder = Address::generate(&env);
    client.initialize(&admin, &recorder);
    (env, admin, recorder, client)
}

fn h(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

// ─────────────────────────────────────────────────────────────────────────────
// Authorization tree
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn only_recorder_may_write_samples() {
    let (env, _, recorder, client) = setup();
    let other = Address::generate(&env);
    assert_eq!(
        client.try_record_sample(
            &other,
            &h(&env, 1),
            &SliMetric::Availability,
            &h(&env, 2),
            &100,
            &200,
            &true,
            &0,
            &0,
        ),
        Err(Ok(Error::NotRecorder))
    );
    // Correct recorder succeeds.
    client.record_sample(
        &recorder,
        &h(&env, 1),
        &SliMetric::Availability,
        &h(&env, 2),
        &100,
        &200,
        &true,
        &0,
        &0,
    );
}

#[test]
fn only_admin_may_rotate_recorder() {
    let (_env, admin, recorder, client) = setup();
    let impostor = Address::generate(&_env);
    assert_eq!(
        client.try_set_recorder(&impostor, &recorder),
        Err(Ok(Error::NotAdmin))
    );
    // Correct admin succeeds.
    let new_rec = Address::generate(&_env);
    client.set_recorder(&admin, &new_rec);
}

#[test]
fn double_initialize_is_rejected() {
    let (env, admin, recorder, client) = setup();
    assert_eq!(
        client.try_initialize(&admin, &recorder),
        Err(Ok(Error::AlreadyInitialized))
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// State transitions and lifecycle
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn operation_latency_aggregate_accumulates_correctly() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 10);

    // Sample 1: 60 s, succeeded.
    let agg = client.record_sample(
        &recorder,
        &scope,
        &SliMetric::OperationLatency,
        &h(&env, 11),
        &100,
        &160,
        &true,
        &0,
        &0,
    );
    assert_eq!(agg.sample_count, 1);
    assert_eq!(agg.failure_count, 0);
    assert_eq!(agg.duration_total_seconds, 60);
    assert_eq!(agg.duration_max_seconds, 60);
    assert_eq!(agg.day, 0);

    // Sample 2: 120 s, failed.
    let agg2 = client.record_sample(
        &recorder,
        &scope,
        &SliMetric::OperationLatency,
        &h(&env, 12),
        &200,
        &320,
        &false,
        &0,
        &0,
    );
    assert_eq!(agg2.sample_count, 2);
    assert_eq!(agg2.failure_count, 1);
    assert_eq!(agg2.duration_total_seconds, 180);
    assert_eq!(agg2.duration_max_seconds, 120);
}

#[test]
fn availability_probe_tracks_failures() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 20);

    client.record_sample(
        &recorder, &scope, &SliMetric::Availability, &h(&env, 21),
        &100, &105, &true, &0, &0,
    );
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::Availability, &h(&env, 22),
        &200, &210, &false, &0, &0,
    );
    assert_eq!(agg.sample_count, 2);
    assert_eq!(agg.failure_count, 1);
}

#[test]
fn job_index_delay_latency_recorded() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 30);
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::JobIndexDelay, &h(&env, 31),
        &0, &300, &true, &0, &0,
    );
    assert_eq!(agg.duration_total_seconds, 300);
    assert_eq!(agg.failure_count, 0);
}

#[test]
fn search_freshness_latency_recorded() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 40);
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::SearchFreshness, &h(&env, 41),
        &0, &45, &true, &0, &0,
    );
    assert_eq!(agg.sample_count, 1);
    assert_eq!(agg.duration_total_seconds, 45);
}

#[test]
fn notification_success_lag_recorded() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 50);
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::NotificationSuccess, &h(&env, 51),
        &0, &5, &true, &0, &0,
    );
    assert_eq!(agg.sample_count, 1);
    assert_eq!(agg.duration_total_seconds, 5);
}

#[test]
fn calendar_sync_lag_recorded() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 60);
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::CalendarSync, &h(&env, 61),
        &0, &12, &false, &0, &0,
    );
    assert_eq!(agg.failure_count, 1);
}

#[test]
fn verification_latency_recorded() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 70);
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::VerificationLatency, &h(&env, 71),
        &0, &600, &true, &0, &0,
    );
    assert_eq!(agg.duration_max_seconds, 600);
}

#[test]
fn settlement_latency_accumulates_drift() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 80);

    // Sample 1: expected 1_000, actual 975 → drift -25 / absolute 25.
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::SettlementLatency, &h(&env, 81),
        &0, &500, &true, &1_000, &975,
    );
    assert_eq!(agg.settlement_count, 1);
    assert_eq!(agg.net_drift_total, -25);
    assert_eq!(agg.absolute_drift_total, 25);
    assert_eq!(agg.absolute_drift_max, 25);

    // Sample 2: expected 500, actual 550 → drift +50 / absolute 50.
    let agg2 = client.record_sample(
        &recorder, &scope, &SliMetric::SettlementLatency, &h(&env, 82),
        &0, &600, &true, &500, &550,
    );
    assert_eq!(agg2.settlement_count, 2);
    assert_eq!(agg2.net_drift_total, 25);       // -25 + 50
    assert_eq!(agg2.absolute_drift_total, 75);  // 25 + 50
    assert_eq!(agg2.absolute_drift_max, 50);
}

// ─────────────────────────────────────────────────────────────────────────────
// Replay resistance
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn duplicate_sample_id_is_rejected() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 90);
    let sample = h(&env, 91);

    client.record_sample(
        &recorder, &scope, &SliMetric::Availability,
        &sample, &0, &10, &true, &0, &0,
    );
    // Exact retry → rejected.
    assert_eq!(
        client.try_record_sample(
            &recorder, &scope, &SliMetric::Availability,
            &sample, &0, &10, &true, &0, &0,
        ),
        Err(Ok(Error::DuplicateSample))
    );
    // Different sample_id on same scope/metric/day → accepted.
    client.record_sample(
        &recorder, &scope, &SliMetric::Availability,
        &h(&env, 92), &0, &10, &true, &0, &0,
    );
}

#[test]
fn same_sample_id_on_different_day_is_allowed() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 95);
    let sample = h(&env, 96);

    // Day 0: observed_at = 10 s.
    env.ledger().set_timestamp(1_000);
    client.record_sample(
        &recorder, &scope, &SliMetric::Availability,
        &sample, &0, &10, &true, &0, &0,
    );

    // Advance to day 1.
    env.ledger().set_timestamp(100_000);
    client.record_sample(
        &recorder, &scope, &SliMetric::Availability,
        &sample, &86_400, &86_410, &true, &0, &0,
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Input validation / expiry
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn rejects_zero_scope_or_sample_id() {
    let (env, _, recorder, client) = setup();
    let zero = BytesN::from_array(&env, &[0u8; 32]);

    assert_eq!(
        client.try_record_sample(
            &recorder, &zero, &SliMetric::Availability,
            &h(&env, 1), &0, &10, &true, &0, &0,
        ),
        Err(Ok(Error::EmptyReference))
    );
    assert_eq!(
        client.try_record_sample(
            &recorder, &h(&env, 1), &SliMetric::Availability,
            &zero, &0, &10, &true, &0, &0,
        ),
        Err(Ok(Error::EmptyReference))
    );
}

#[test]
fn rejects_started_at_after_observed_at() {
    let (env, _, recorder, client) = setup();
    assert_eq!(
        client.try_record_sample(
            &recorder, &h(&env, 2), &SliMetric::Availability,
            &h(&env, 3), &500, &100, &true, &0, &0,
        ),
        Err(Ok(Error::InvalidTimestamp))
    );
}

#[test]
fn rejects_observed_at_in_the_future() {
    let (env, _, recorder, client) = setup();
    // ledger timestamp = 1_000; observed_at = 2_000 > now.
    assert_eq!(
        client.try_record_sample(
            &recorder, &h(&env, 4), &SliMetric::Availability,
            &h(&env, 5), &500, &2_000, &true, &0, &0,
        ),
        Err(Ok(Error::InvalidTimestamp))
    );
}

#[test]
fn rejects_duration_exceeding_max() {
    let (env, _, recorder, client) = setup();
    // Push ledger forward so observed_at is not "in the future".
    env.ledger().set_timestamp(10_000_000);
    assert_eq!(
        client.try_record_sample(
            &recorder, &h(&env, 6), &SliMetric::Availability,
            &h(&env, 7), &0, &7_776_001, &true, &0, &0,
        ),
        Err(Ok(Error::MeasurementTooLong))
    );
}

#[test]
fn rejects_nonzero_amounts_on_non_settlement_metrics() {
    let (env, _, recorder, client) = setup();
    assert_eq!(
        client.try_record_sample(
            &recorder, &h(&env, 8), &SliMetric::OperationLatency,
            &h(&env, 9), &0, &10, &true, &100, &0,
        ),
        Err(Ok(Error::InvalidAmounts))
    );
}

#[test]
fn rejects_negative_amounts_on_settlement_metric() {
    let (env, _, recorder, client) = setup();
    assert_eq!(
        client.try_record_sample(
            &recorder, &h(&env, 13), &SliMetric::SettlementLatency,
            &h(&env, 14), &0, &10, &true, &-1, &100,
        ),
        Err(Ok(Error::InvalidAmounts))
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Storage bounds / TTL
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn get_aggregate_returns_metrics_not_found_for_unknown_key() {
    let (env, _, _, client) = setup();
    assert_eq!(
        client.try_get_aggregate(&h(&env, 99), &SliMetric::Availability, &0),
        Err(Ok(Error::MetricsNotFound))
    );
}

#[test]
fn get_aggregate_matches_recorded_data() {
    let (env, _, recorder, client) = setup();
    let scope = h(&env, 100);
    let agg = client.record_sample(
        &recorder, &scope, &SliMetric::JobIndexDelay,
        &h(&env, 101), &0, &400, &true, &0, &0,
    );
    let fetched = client.get_aggregate(&scope, &SliMetric::JobIndexDelay, &0);
    assert_eq!(fetched, agg);
}

// ─────────────────────────────────────────────────────────────────────────────
// Event schema
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn sliupd_event_emitted_on_record() {
    use soroban_sdk::testutils::Events as _;

    let (env, _, recorder, client) = setup();
    let scope = h(&env, 110);
    client.record_sample(
        &recorder, &scope, &SliMetric::Availability,
        &h(&env, 111), &0, &50, &true, &0, &0,
    );
    // At least one event with SLIUPD topic must exist.
    let events = env.events().all();
    assert!(!events.is_empty());
}

#[test]
fn slirec_event_emitted_on_recorder_rotation() {
    use soroban_sdk::testutils::Events as _;

    let (env, admin, _, client) = setup();
    let new_rec = Address::generate(&env);
    client.set_recorder(&admin, &new_rec);
    let events = env.events().all();
    assert!(!events.is_empty());
}

// ─────────────────────────────────────────────────────────────────────────────
// Recorder rotation
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn old_recorder_rejected_after_rotation() {
    let (env, admin, old_rec, client) = setup();
    let new_rec = Address::generate(&env);
    client.set_recorder(&admin, &new_rec);

    assert_eq!(
        client.try_record_sample(
            &old_rec, &h(&env, 120), &SliMetric::Availability,
            &h(&env, 121), &0, &10, &true, &0, &0,
        ),
        Err(Ok(Error::NotRecorder))
    );
    // New recorder works.
    client.record_sample(
        &new_rec, &h(&env, 120), &SliMetric::Availability,
        &h(&env, 122), &0, &10, &true, &0, &0,
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Resource budget
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn error_codes_are_stable() {
    // Verify discriminant values used in XDR/indexers do not drift.
    assert_eq!(Error::NotInitialized as u32, 1);
    assert_eq!(Error::AlreadyInitialized as u32, 2);
    assert_eq!(Error::NotAdmin as u32, 3);
    assert_eq!(Error::NotRecorder as u32, 4);
    assert_eq!(Error::EmptyReference as u32, 5);
    assert_eq!(Error::InvalidTimestamp as u32, 6);
    assert_eq!(Error::MeasurementTooLong as u32, 7);
    assert_eq!(Error::InvalidAmounts as u32, 8);
    assert_eq!(Error::DuplicateSample as u32, 9);
    assert_eq!(Error::DailyLimitReached as u32, 10);
    assert_eq!(Error::Overflow as u32, 11);
    assert_eq!(Error::MetricsNotFound as u32, 12);
}

#[test]
fn metric_discriminants_are_stable() {
    assert_eq!(SliMetric::OperationLatency as u32, 1);
    assert_eq!(SliMetric::Availability as u32, 2);
    assert_eq!(SliMetric::JobIndexDelay as u32, 3);
    assert_eq!(SliMetric::SearchFreshness as u32, 4);
    assert_eq!(SliMetric::NotificationSuccess as u32, 5);
    assert_eq!(SliMetric::CalendarSync as u32, 6);
    assert_eq!(SliMetric::VerificationLatency as u32, 7);
    assert_eq!(SliMetric::SettlementLatency as u32, 8);
}
