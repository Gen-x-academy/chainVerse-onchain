extern crate std;

use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    Address, BytesN, Env, Symbol, TryFromVal,
};

use crate::{
    CareerInterviewRescheduling, CareerInterviewReschedulingClient, ContractError, Reschedule,
    RescheduleInput, Role, State,
};

const NOW: u64 = 5_000_000;
const DAY: u64 = 86_400;

struct Fixture {
    env: Env,
    client: CareerInterviewReschedulingClient<'static>,
    admin: Address,
    candidate: Address,
    interviewer: Address,
    auditor: Address,
    stranger: Address,
    tenant: BytesN<32>,
    other_tenant: BytesN<32>,
    interview: BytesN<32>,
}

fn id(env: &Env, fill: u8) -> BytesN<32> {
    BytesN::from_array(env, &[fill; 32])
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let contract_id = env.register(CareerInterviewRescheduling, ());
    let client = CareerInterviewReschedulingClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let candidate = Address::generate(&env);
    let interviewer = Address::generate(&env);
    let auditor = Address::generate(&env);
    let stranger = Address::generate(&env);
    client.initialize(&admin);
    let tenant = id(&env, 1);
    let other_tenant = id(&env, 2);
    for (who, role) in [
        (&candidate, Role::Candidate),
        (&interviewer, Role::Interviewer),
        (&auditor, Role::Auditor),
    ] {
        client.set_role(&admin, who, &tenant, &role, &true, &0);
    }
    let interview = id(&env, 9);
    Fixture {
        env,
        client,
        admin,
        candidate,
        interviewer,
        auditor,
        stranger,
        tenant,
        other_tenant,
        interview,
    }
}

fn input(f: &Fixture, proposal: u8, start: u64) -> RescheduleInput {
    RescheduleInput {
        tenant: f.tenant.clone(),
        interview: f.interview.clone(),
        proposal: id(&f.env, proposal),
        new_start: start,
        reason_code: 2,
        reason_hash: id(&f.env, 100),
        conflict_hash: id(&f.env, 101),
        access_hash: id(&f.env, 102),
        calendar_hash: id(&f.env, 103),
        notice_hash: id(&f.env, 104),
        expires_at: start - 2 * DAY,
    }
}

fn propose(f: &Fixture, proposal: u8, start: u64) -> u32 {
    f.client.propose(&f.candidate, &f.tenant, &input(f, proposal, start))
}

fn err_propose(f: &Fixture, who: &Address, tenant: &BytesN<32>, input: &RescheduleInput) -> ContractError {
    f.client.try_propose(who, tenant, input).unwrap_err().unwrap()
}

#[test]
fn initialization_is_one_time_and_version_is_stable() {
    let f = setup();
    assert_eq!(f.client.version(), 1);
    assert_eq!(
        f.client.try_initialize(&f.admin).unwrap_err().unwrap(),
        ContractError::AlreadyInitialized
    );
}

#[test]
fn authorization_tree_is_deny_by_default_and_tenant_scoped() {
    let f = setup();
    let mut input = input(&f, 10, NOW + 3 * DAY);
    assert_eq!(err_propose(&f, &f.stranger, &f.tenant, &input), ContractError::Unauthorized);
    assert_eq!(err_propose(&f, &f.candidate, &f.other_tenant, &input), ContractError::Unauthorized);
    input.tenant = f.other_tenant.clone();
    assert_eq!(err_propose(&f, &f.interviewer, &f.tenant, &input), ContractError::TenantMismatch);
    assert_eq!(err_propose(&f, &f.auditor, &f.tenant, &input), ContractError::Unauthorized);
    propose(&f, 10, NOW + 3 * DAY);
    assert_eq!(
        f.client.try_get(&f.stranger, &f.tenant, &f.interview, &id(&f.env, 10)).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    let record: Reschedule = f.client.get(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 10));
    assert_eq!(record.state, State::Proposed);
}

#[test]
fn propose_stores_only_commitments_and_validates_notice_and_expiry() {
    let f = setup();
    assert_eq!(err_propose(&f, &f.candidate, &f.tenant, &input(&f, 11, NOW + DAY / 2)), ContractError::InvalidInput);
    let mut bad = input(&f, 11, NOW + 3 * DAY);
    bad.expires_at = bad.new_start + 1;
    assert_eq!(err_propose(&f, &f.candidate, &f.tenant, &bad), ContractError::InvalidInput);
    propose(&f, 11, NOW + 3 * DAY);
    let events = f.env.events().all();
    assert!(events.iter().any(|(_, topics, _)| {
        topics.len() == 1
            && Symbol::try_from_val(&f.env, &topics.get(0).unwrap()).unwrap() == Symbol::new(&f.env, "RSPROP")
    }));
    let record: Reschedule = f.client.get(&f.candidate, &f.tenant, &f.interview, &id(&f.env, 11));
    assert_eq!(record.reason_hash, id(&f.env, 100));
    assert_eq!(record.conflict_hash, id(&f.env, 101));
    assert_eq!(record.access_hash, id(&f.env, 102));
    assert_eq!(record.calendar_hash, id(&f.env, 103));
    assert_eq!(record.version, 1);
    assert_eq!(record.decided_at, 0);
}

#[test]
fn identical_retry_is_a_no_op_and_payload_reuse_is_rejected() {
    let f = setup();
    assert_eq!(propose(&f, 12, NOW + 3 * DAY), 1);
    assert_eq!(propose(&f, 12, NOW + 3 * DAY), 1);
    let mut changed = input(&f, 12, NOW + 3 * DAY);
    changed.reason_code = 3;
    assert_eq!(err_propose(&f, &f.candidate, &f.tenant, &changed), ContractError::AlreadyExists);
}

#[test]
fn approval_is_counterparty_only_replay_safe_and_version_checked() {
    let f = setup();
    propose(&f, 13, NOW + 3 * DAY);
    let decision = id(&f.env, 200);
    assert_eq!(
        f.client.try_approve(&f.candidate, &f.tenant, &f.interview, &id(&f.env, 13), &1, &decision).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(
        f.client.try_approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 13), &2, &decision).unwrap_err().unwrap(),
        ContractError::Stale
    );
    assert_eq!(f.client.approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 13), &1, &decision), 2);
    assert_eq!(f.client.approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 13), &2, &decision), 2);
    assert_eq!(
        f.client.try_approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 13), &2, &id(&f.env, 201)).unwrap_err().unwrap(),
        ContractError::InvalidTransition
    );
    let record: Reschedule = f.client.get(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 13));
    assert_eq!(record.state, State::Applied);
    assert_eq!(f.client.open_for(&f.auditor, &f.tenant, &f.interview), None);
}

#[test]
fn decline_is_replay_safe_and_blocks_later_approval() {
    let f = setup();
    propose(&f, 14, NOW + 3 * DAY);
    let decision = id(&f.env, 202);
    assert_eq!(f.client.decline(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 14), &1, &decision), 2);
    assert_eq!(f.client.decline(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 14), &2, &decision), 2);
    assert_eq!(
        f.client.try_approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 14), &2, &decision).unwrap_err().unwrap(),
        ContractError::InvalidTransition
    );
}

#[test]
fn expiry_and_ttl_survival() {
    let f = setup();
    propose(&f, 15, NOW + 3 * DAY);
    assert_eq!(
        f.client.try_expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 15)).unwrap_err().unwrap(),
        ContractError::InvalidInput
    );
    // Move past the approval window but stay inside the record TTL.
    f.env.ledger().set_timestamp(NOW + 6 * DAY);
    assert_eq!(f.client.expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 15)), 2);
    assert_eq!(f.client.expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 15)), 2);
    let record: Reschedule = f.client.get(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 15));
    assert_eq!(record.state, State::Expired);
}

#[test]
fn one_open_proposal_and_bounded_change_history() {
    let f = setup();
    propose(&f, 20, NOW + 3 * DAY);
    assert_eq!(err_propose(&f, &f.interviewer, &f.tenant, &input(&f, 21, NOW + 4 * DAY)), ContractError::LimitReached);
    f.env.ledger().set_timestamp(NOW + 6 * DAY);
    f.client.expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 20));
    // 16 applied changes are allowed; the 17th is refused.
    for n in 0u8..16 {
        let proposal = 30 + n;
        let start = NOW + 20 * DAY + n as u64;
        f.env.ledger().set_timestamp(NOW + 7 * DAY + n as u64);
        let mut i = input(&f, proposal, start);
        i.expires_at = NOW + 15 * DAY + n as u64;
        f.client.propose(&f.candidate, &f.tenant, &i);
        f.client.approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, proposal), &1, &id(&f.env, 210 + n));
    }
    f.env.ledger().set_timestamp(NOW + 24 * DAY);
    let mut too_many = input(&f, 60, NOW + 40 * DAY);
    too_many.expires_at = NOW + 32 * DAY;
    f.client.propose(&f.candidate, &f.tenant, &too_many);
    assert_eq!(
        f.client.try_approve(&f.interviewer, &f.tenant, &f.interview, &id(&f.env, 60), &1, &id(&f.env, 226)).unwrap_err().unwrap(),
        ContractError::LimitReached
    );
}
