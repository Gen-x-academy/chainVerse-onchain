extern crate std;

use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events, Ledger},
    Address, BytesN, Env, Symbol, TryFromVal,
};

use crate::{
    CareerInterviewFairness, CareerInterviewFairnessClient, ContractError, Dimension, Metrics,
    MetricsInput, Role, State,
};

const NOW: u64 = 5_000_000;
const DAY: u64 = 86_400;

struct Fixture {
    env: Env,
    client: CareerInterviewFairnessClient<'static>,
    admin: Address,
    analyst: Address,
    auditor: Address,
    viewer: Address,
    stranger: Address,
    tenant: BytesN<32>,
    period: BytesN<32>,
    report: BytesN<32>,
}

fn id(env: &Env, fill: u8) -> BytesN<32> {
    BytesN::from_array(env, &[fill; 32])
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let contract_id = env.register(CareerInterviewFairness, ());
    let client = CareerInterviewFairnessClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let analyst = Address::generate(&env);
    let auditor = Address::generate(&env);
    let viewer = Address::generate(&env);
    let stranger = Address::generate(&env);
    client.initialize(&admin);
    let tenant = id(&env, 1);
    for (who, role) in [
        (&analyst, Role::Analyst),
        (&auditor, Role::Auditor),
        (&viewer, Role::Viewer),
    ] {
        client.set_role(&admin, who, &tenant, &role, &true, &0);
    }
    let period = id(&env, 2);
    let report = id(&env, 3);
    Fixture {
        env,
        client,
        admin,
        analyst,
        auditor,
        viewer,
        stranger,
        tenant,
        period,
        report,
    }
}

fn input(f: &Fixture, cohort: u32) -> MetricsInput {
    MetricsInput {
        tenant: f.tenant.clone(),
        period: f.period.clone(),
        report: f.report.clone(),
        dimension: Dimension::Overall,
        cohort,
        stage_seconds_total: 360_000,
        score_sum: 4_200,
        score_squares: 1_800_000,
        dropoffs: 20,
        accommodations: 10,
        passed: 30,
        failed: 20,
        withdrawn: 10,
        analysis_hash: id(&f.env, 100),
        expires_at: NOW + 30 * DAY,
    }
}

fn get(f: &Fixture) -> Metrics {
    f.client.get(&f.viewer, &f.tenant, &f.period, &f.report)
}

#[test]
fn initialization_authorization_and_version() {
    let f = setup();
    assert_eq!(f.client.version(), 1);
    assert_eq!(f.client.try_initialize(&f.admin).unwrap_err().unwrap(), ContractError::AlreadyInitialized);
    assert_eq!(
        f.client.try_submit(&f.stranger, &f.tenant, &input(&f, 100)).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(
        f.client.try_submit(&f.auditor, &f.tenant, &input(&f, 100)).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(f.client.submit(&f.analyst, &f.tenant, &input(&f, 100)), 1);
}

#[test]
fn small_cohorts_and_small_outcome_groups_are_suppressed() {
    let f = setup();
    let mut small = input(&f, 9);
    assert_eq!(f.client.try_submit(&f.analyst, &f.tenant, &small).unwrap_err().unwrap(), ContractError::Suppressed);
    small.cohort = 40;
    small.passed = 5;
    assert_eq!(f.client.try_submit(&f.analyst, &f.tenant, &small).unwrap_err().unwrap(), ContractError::Suppressed);
}

#[test]
fn submit_stores_aggregates_and_only_authorized_dimensions() {
    let f = setup();
    assert_eq!(f.client.submit(&f.analyst, &f.tenant, &input(&f, 60)), 1);
    let events = f.env.events().all();
    assert_eq!(events.len(), 1);
    let (_, topics, _) = events.get(0).unwrap();
    assert_eq!(Symbol::try_from_val(&f.env, &topics.get(0).unwrap()).unwrap(), symbol_short!("FAIRSUB"));
    let record = get(&f);
    assert_eq!(record.dimension, Dimension::Overall);
    assert_eq!(record.cohort, 60);
    assert_eq!(record.score_sum, 4_200);
    assert_eq!(record.accommodations, 10);
    assert_eq!(record.analyst, f.analyst);
    assert_eq!(record.state, State::Draft);
    assert_eq!(record.version, 1);
}

#[test]
fn replay_is_a_no_op_and_payload_reuse_is_rejected() {
    let f = setup();
    let input = input(&f, 60);
    assert_eq!(f.client.submit(&f.analyst, &f.tenant, &input), 1);
    assert_eq!(f.client.submit(&f.analyst, &f.tenant, &input), 1);
    let mut changed = input;
    changed.score_sum = 5_000;
    assert_eq!(f.client.try_submit(&f.analyst, &f.tenant, &changed).unwrap_err().unwrap(), ContractError::AlreadyExists);
}

#[test]
fn publish_requires_separation_of_duty_and_is_replay_safe() {
    let f = setup();
    f.client.submit(&f.analyst, &f.tenant, &input(&f, 60));
    assert_eq!(
        f.client.try_publish(&f.analyst, &f.tenant, &f.period, &f.report, &1).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(
        f.client.try_publish(&f.viewer, &f.tenant, &f.period, &f.report, &1).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    // Giving the analyst an auditor grant still cannot bypass separation of duty.
    f.client.set_role(&f.admin, &f.analyst, &f.tenant, &Role::Auditor, &true, &0);
    assert_eq!(
        f.client.try_publish(&f.analyst, &f.tenant, &f.period, &f.report, &1).unwrap_err().unwrap(),
        ContractError::SeparationOfDuty
    );
    assert_eq!(f.client.publish(&f.auditor, &f.tenant, &f.period, &f.report, &1), 2);
    assert_eq!(f.client.publish(&f.auditor, &f.tenant, &f.period, &f.report, &2), 2);
    assert_eq!(get(&f).state, State::Published);
}
