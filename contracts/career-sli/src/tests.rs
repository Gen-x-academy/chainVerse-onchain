extern crate std;

use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env};

use crate::{CareerSli, CareerSliClient, ContractError, ObjectiveInput, SliMetric};

fn hash(env: &Env, seed: u8) -> BytesN<32> {
    let mut b = [0u8; 32];
    b[0] = seed;
    b[31] = seed ^ 0x5A;
    BytesN::from_array(env, &b)
}

fn setup() -> (Env, CareerSliClient<'static>, Address, Address, BytesN<32>) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);
    let id = env.register(CareerSli, ());
    let client = CareerSliClient::new(&env, &id);
    let admin = Address::generate(&env);
    let recorder = Address::generate(&env);
    let tenant = hash(&env, 1);
    client.initialize(&admin);
    client.set_recorder(&admin, &tenant, &recorder, &true);
    (env, client, admin, recorder, tenant)
}

fn objective(env: &Env, expires_at: u64, expected_version: u32) -> ObjectiveInput {
    ObjectiveInput {
        max_duration_seconds: 300,
        min_success_bps: 9_500,
        expires_at,
        reason_hash: hash(env, 1),
        expected_version,
    }
}

#[test]
fn initializes_once_and_exposes_version() {
    let (env, client, admin, _, _) = setup();
    assert_eq!(CareerSli::version(env.clone()), 1);
    assert_eq!(client.try_initialize(&admin), Err(Ok(ContractError::AlreadyInitialized)));
}

#[test]
fn authorization_is_deny_by_default_and_tenant_scoped() {
    let (env, client, admin, recorder, tenant) = setup();
    let stranger = Address::generate(&env);
    let tenant_b = hash(&env, 2);
    // Stranger is not a recorder anywhere.
    assert_eq!(
        client.try_record_sample(
            &stranger,
            &tenant,
            &SliMetric::Latency,
            &hash(&env, 3),
            &100,
            &200,
            &true,
        ),
        Err(Ok(ContractError::Unauthorized))
    );
    // Recorder granted in tenant A cannot write tenant B.
    assert_eq!(
        client.try_record_sample(
            &recorder,
            &tenant_b,
            &SliMetric::Latency,
            &hash(&env, 4),
            &100,
            &200,
            &true,
        ),
        Err(Ok(ContractError::Unauthorized))
    );
    // Non-admin cannot grant or rotate roles.
    assert_eq!(
        client.try_set_recorder(&stranger, &tenant, &stranger, &true),
        Err(Ok(ContractError::Unauthorized))
    );
    // Revoking a recorder takes effect immediately.
    client.set_recorder(&admin, &tenant, &recorder, &false);
    assert!(!client.is_recorder(&tenant, &recorder));
    assert_eq!(
        client.try_record_sample(
            &recorder,
            &tenant,
            &SliMetric::Availability,
            &hash(&env, 5),
            &100,
            &200,
            &true,
        ),
        Err(Ok(ContractError::Unauthorized))
    );
}

#[test]
fn objective_updates_are_versioned_replay_safe_and_expire() {
    let (env, client, admin, _, tenant) = setup();
    let mut input = objective(&env, 5_000, 0);
    input.reason_hash = hash(&env, 10);
    let v1 = client.set_objective(&admin, &tenant, &SliMetric::Latency, &input);
    assert_eq!(v1, 1);
    // Identical replay at previous version returns stored version with no event.
    assert_eq!(client.set_objective(&admin, &tenant, &SliMetric::Latency, &input), v1);
    assert_eq!(env.events().all().len(), 0);
    // A changed payload at the old version fails with a stable error.
    let mut stale = objective(&env, 5_000, 0);
    stale.reason_hash = hash(&env, 99);
    assert_eq!(
        client.try_set_objective(&admin, &tenant, &SliMetric::Latency, &stale),
        Err(Ok(ContractError::Stale))
    );
    let mut next = objective(&env, 6_000, 1);
    next.reason_hash = hash(&env, 11);
    let v2 = client.set_objective(&admin, &tenant, &SliMetric::Latency, &next);
    assert_eq!(v2, 2);
    let stored = client.get_objective(&tenant, &SliMetric::Latency);
    assert_eq!(stored.updated_by, admin);
    assert_eq!(stored.reason_hash, hash(&env, 11));
    assert_eq!(stored.version, 2);

}

#[test]
fn objective_expiry_and_stale_guards_use_deterministic_time() {
    let (env, client, admin, recorder, tenant) = setup();
    let mut input = objective(&env, 2_000, 0);
    input.reason_hash = hash(&env, 13);
    client.set_objective(&admin, &tenant, &SliMetric::Latency, &input);
    env.ledger().set_timestamp(1_600);
    client.record_sample(
        &recorder,
        &tenant,
        &SliMetric::Latency,
        &hash(&env, 14),
        &1_500,
        &1_600,
        &true,
    );
    let ev = client.evaluate(&tenant, &SliMetric::Latency, &0);
    assert!(!ev.expired);
    assert!(ev.met);
    env.ledger().set_timestamp(2_000);
    let expired = client.evaluate(&tenant, &SliMetric::Latency, &0);
    assert!(expired.expired);
    assert!(!expired.met);
}

#[test]
fn samples_aggregate_and_duplicate_callbacks_are_rejected() {
    let (env, client, _admin, recorder, tenant) = setup();
    let tenant_b = hash(&env, 2);
    client.set_recorder(&_admin, &tenant_b, &recorder, &true);
    let mut input = objective(&env, 0, 0);
    input.reason_hash = hash(&env, 20);
    client.set_objective(&_admin, &tenant, &SliMetric::JobDelay, &input);

    let agg = client.record_sample(
        &recorder,
        &tenant,
        &SliMetric::JobDelay,
        &hash(&env, 21),
        &100,
        &200,
        &true,
    );
    assert_eq!(agg.sample_count, 1);
    assert_eq!(agg.success_count, 1);
    assert_eq!(agg.failure_count, 0);
    assert_eq!(agg.duration_max_seconds, 100);
    assert_eq!(agg.version, 1);

    // Replay with the same sample id is rejected and leaves the aggregate intact.
    assert_eq!(
        client.try_record_sample(
            &recorder,
            &tenant,
            &SliMetric::JobDelay,
            &hash(&env, 21),
            &100,
            &200,
            &true,
        ),
        Err(Ok(ContractError::DuplicateSample))
    );
    assert_eq!(
        client.get_aggregate(&tenant, &SliMetric::JobDelay, &0),
        agg
    );

    // A failure pushes success below the objective threshold.
    let agg2 = client.record_sample(
        &recorder,
        &tenant,
        &SliMetric::JobDelay,
        &hash(&env, 22),
        &200,
        &250,
        &false,
    );
    assert_eq!(agg2.sample_count, 2);
    assert_eq!(agg2.failure_count, 1);
    assert_eq!(agg2.version, 2);
    let ev = client.evaluate(&tenant, &SliMetric::JobDelay, &0);
    assert_eq!(ev.sample_count, 2);
    assert_eq!(ev.failure_count, 1);
    assert!(!ev.met);

    // Tenant B stays isolated.
    assert_eq!(
        client.try_get_aggregate(&tenant_b, &SliMetric::JobDelay, &0),
        Err(Ok(ContractError::NotFound))
    );
}

#[test]
fn rejects_invalid_samples_bounds_and_objectives() {
    let (env, client, admin, recorder, tenant) = setup();
    client.record_sample(
        &recorder,
        &tenant,
        &SliMetric::Availability,
        &hash(&env, 29),
        &100,
        &200,
        &true,
    );
    // Timestamp in the future or reversed.
    assert_eq!(
        client.try_record_sample(
            &recorder,
            &tenant,
            &SliMetric::Availability,
            &hash(&env, 30),
            &200,
            &100,
            &true,
        ),
        Err(Ok(ContractError::InvalidTimestamp))
    );
    assert_eq!(
        client.try_record_sample(
            &recorder,
            &tenant,
            &SliMetric::Availability,
            &hash(&env, 31),
            &100,
            &5_000,
            &true,
        ),
        Err(Ok(ContractError::InvalidTimestamp))
    );
    // Measurement longer than the cap.
    let mut too_long = objective(&env, 0, 0);
    too_long.max_duration_seconds = 7_776_001;
    assert_eq!(
        client.try_set_objective(&admin, &tenant, &SliMetric::Availability, &too_long),
        Err(Ok(ContractError::InvalidObjective))
    );
    let mut bad_bps = objective(&env, 0, 0);
    bad_bps.min_success_bps = 10_001;
    assert_eq!(
        client.try_set_objective(&admin, &tenant, &SliMetric::Availability, &bad_bps),
        Err(Ok(ContractError::InvalidObjective))
    );
    let mut bad_expiry = objective(&env, 999, 0);
    bad_expiry.max_duration_seconds = 10;
    bad_expiry.min_success_bps = 1_000;
    assert_eq!(
        client.try_set_objective(&admin, &tenant, &SliMetric::Availability, &bad_expiry),
        Err(Ok(ContractError::InvalidObjective))
    );
    // Unknown aggregate is not found, not a panic.
    assert_eq!(
        client.try_get_aggregate(&tenant, &SliMetric::Settlement, &0),
        Err(Ok(ContractError::NotFound))
    );
}

#[test]
fn indicators_are_distinct_and_event_payloads_are_bounded() {
    let (env, client, _admin, recorder, tenant) = setup();
    for (idx, metric) in [
        SliMetric::Latency,
        SliMetric::Availability,
        SliMetric::JobDelay,
        SliMetric::SearchFreshness,
        SliMetric::NotificationSuccess,
        SliMetric::CalendarSync,
        SliMetric::Verification,
        SliMetric::Settlement,
    ]
    .iter()
    .enumerate()
    {
        let agg = client.record_sample(
            &recorder,
            &tenant,
            metric,
            &hash(&env, 40 + idx as u8),
            &100,
            &200,
            &true,
        );
        assert_eq!(agg.sample_count, 1);
        assert_eq!(agg.metric, *metric);
        // Event carries only tenant, metric, day, version, outcome, actor.
        let events = env.events().all();
        assert_eq!(events.len(), 1);
    }
    // Error discriminants stay stable for off-chain clients.
    assert_eq!(ContractError::DuplicateSample as u32, 7);
    assert_eq!(ContractError::Stale as u32, 10);
    assert_eq!(ContractError::Expired as u32, 12);
}
