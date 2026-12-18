extern crate std;

use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events, Ledger},
    Address, BytesN, Env, Symbol, TryFromVal,
};

use crate::{
    CareerInterviewAttendance, CareerInterviewAttendanceClient, ContractError, Incident,
    IncidentInput, Kind, Role, State,
};

const NOW: u64 = 5_000_000;
const DAY: u64 = 86_400;

struct Fixture {
    env: Env,
    client: CareerInterviewAttendanceClient<'static>,
    admin: Address,
    candidate: Address,
    interviewer: Address,
    coordinator: Address,
    auditor: Address,
    stranger: Address,
    tenant: BytesN<32>,
    interview: BytesN<32>,
}

fn id(env: &Env, fill: u8) -> BytesN<32> {
    BytesN::from_array(env, &[fill; 32])
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let contract_id = env.register(CareerInterviewAttendance, ());
    let client = CareerInterviewAttendanceClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let candidate = Address::generate(&env);
    let interviewer = Address::generate(&env);
    let coordinator = Address::generate(&env);
    let auditor = Address::generate(&env);
    let stranger = Address::generate(&env);
    client.initialize(&admin);
    let tenant = id(&env, 1);
    for (who, role) in [
        (&candidate, Role::Candidate),
        (&interviewer, Role::Interviewer),
        (&coordinator, Role::Coordinator),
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
        coordinator,
        auditor,
        stranger,
        tenant,
        interview,
    }
}

fn input(f: &Fixture, incident: u8, kind: Kind, start: u64) -> IncidentInput {
    IncidentInput {
        tenant: f.tenant.clone(),
        interview: f.interview.clone(),
        incident: id(&f.env, incident),
        kind,
        scheduled_start: start,
        reason_code: 2,
        reason_hash: id(&f.env, 100),
        notice_hash: id(&f.env, 101),
        attendance_hash: id(&f.env, 102),
        escalation_code: 1,
        expires_at: NOW + 10 * DAY,
    }
}

fn get(f: &Fixture, incident: u8) -> Incident {
    f.client.get(&f.auditor, &f.tenant, &f.interview, &id(&f.env, incident))
}

#[test]
fn initialization_and_deny_by_default() {
    let f = setup();
    assert_eq!(f.client.version(), 1);
    assert_eq!(f.client.try_initialize(&f.admin).unwrap_err().unwrap(), ContractError::AlreadyInitialized);
    assert_eq!(
        f.client.try_report(&f.stranger, &f.tenant, &input(&f, 10, Kind::Cancellation, NOW + 3 * DAY)).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(
        f.client.try_get(&f.stranger, &f.tenant, &f.interview, &id(&f.env, 10)).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
}

#[test]
fn cancellation_records_notice_and_reschedule_eligibility() {
    let f = setup();
    assert_eq!(f.client.report(&f.candidate, &f.tenant, &input(&f, 11, Kind::Cancellation, NOW + 3 * DAY)), 1);
    let events = f.env.events().all();
    assert_eq!(events.len(), 1);
    let (_, topics, _) = events.get(0).unwrap();
    assert_eq!(Symbol::try_from_val(&f.env, &topics.get(0).unwrap()).unwrap(), symbol_short!("ATTCAN"));
    let record = get(&f, 11);
    assert_eq!(record.kind, Kind::Cancellation);
    assert_eq!(record.reason_hash, id(&f.env, 100));
    assert!(record.reschedule_eligible);
    assert_eq!(record.state, State::Reported);
    assert_eq!(record.actor_role, Role::Candidate as u32);
    assert_eq!(record.version, 1);
}

#[test]
fn short_notice_cancellation_is_not_eligible_and_late_cancel_is_rejected() {
    let f = setup();
    f.client.report(&f.candidate, &f.tenant, &input(&f, 12, Kind::Cancellation, NOW + DAY / 2));
    assert!(!get(&f, 12).reschedule_eligible);
    let late = input(&f, 13, Kind::Cancellation, NOW - 1);
    assert_eq!(
        f.client.try_report(&f.candidate, &f.tenant, &late).unwrap_err().unwrap(),
        ContractError::InvalidTransition
    );
}

#[test]
fn no_show_requires_the_slot_to_have_started() {
    let f = setup();
    let early = input(&f, 14, Kind::NoShow, NOW + 3 * DAY);
    assert_eq!(
        f.client.try_report(&f.interviewer, &f.tenant, &early).unwrap_err().unwrap(),
        ContractError::InvalidTransition
    );
    f.env.ledger().set_timestamp(NOW + 4 * DAY);
    let mut late = input(&f, 14, Kind::NoShow, NOW + 3 * DAY);
    late.expires_at = NOW + 9 * DAY;
    assert_eq!(f.client.report(&f.interviewer, &f.tenant, &late), 1);
    assert_eq!(get(&f, 14).kind, Kind::NoShow);
    assert!(!get(&f, 14).reschedule_eligible);
}

#[test]
fn replay_is_a_no_op_and_payload_reuse_is_rejected() {
    let f = setup();
    let input = input(&f, 15, Kind::Cancellation, NOW + 3 * DAY);
    assert_eq!(f.client.report(&f.candidate, &f.tenant, &input), 1);
    assert_eq!(f.client.report(&f.candidate, &f.tenant, &input), 1);
    let mut changed = input;
    changed.reason_code = 9;
    assert_eq!(
        f.client.try_report(&f.candidate, &f.tenant, &changed).unwrap_err().unwrap(),
        ContractError::AlreadyExists
    );
}

#[test]
fn finalize_requires_coordinator_and_is_replay_and_version_safe() {
    let f = setup();
    f.client.report(&f.candidate, &f.tenant, &input(&f, 16, Kind::Cancellation, NOW + 3 * DAY));
    let decision = id(&f.env, 200);
    assert_eq!(
        f.client.try_finalize(&f.candidate, &f.tenant, &f.interview, &id(&f.env, 16), &1, &decision).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(
        f.client.try_finalize(&f.coordinator, &f.tenant, &f.interview, &id(&f.env, 16), &2, &decision).unwrap_err().unwrap(),
        ContractError::Stale
    );
    assert_eq!(f.client.finalize(&f.coordinator, &f.tenant, &f.interview, &id(&f.env, 16), &1, &decision), 2);
    assert_eq!(f.client.finalize(&f.coordinator, &f.tenant, &f.interview, &id(&f.env, 16), &2, &decision), 2);
    assert_eq!(get(&f, 16).state, State::Finalized);
}

#[test]
fn expiry_is_replay_safe_and_record_survives_ttl() {
    let f = setup();
    f.client.report(&f.candidate, &f.tenant, &input(&f, 17, Kind::Cancellation, NOW + 3 * DAY));
    assert_eq!(
        f.client.try_expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 17)).unwrap_err().unwrap(),
        ContractError::InvalidInput
    );
    f.env.ledger().set_timestamp(NOW + 11 * DAY);
    assert_eq!(f.client.expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 17)), 2);
    assert_eq!(f.client.expire(&f.auditor, &f.tenant, &f.interview, &id(&f.env, 17)), 2);
    assert_eq!(get(&f, 17).state, State::Expired);
}
