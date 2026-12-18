#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, testutils::Events, Address, BytesN, Env, IntoVal};

fn setup(env: &Env) -> (CareerStipendSchedulesClient<'_>, Address, Address, BytesN<32>) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let payer = Address::generate(env);
    let tenant = BytesN::from_array(env, &[1u8; 32]);
    let client = CareerStipendSchedulesClient::new(env, &env.register(CareerStipendSchedules, ()));
    client.initialize(&admin);
    client.grant_role(&admin, &tenant, &payer, &Role::PayerAdmin);
    (client, admin, payer, tenant)
}

fn hash(env: &Env, b: u8) -> BytesN<32> {
    BytesN::from_array(env, &[b; 32])
}

fn base_request(env: &Env) -> ConfigureScheduleRequest {
    ConfigureScheduleRequest {
        schedule_id: hash(env, 10),
        recipient_commitment: hash(env, 20),
        asset: hash(env, 30),
        amount: 1_000,
        fee_bps: 100,
        cadence_days: 30,
        milestone_hash: hash(env, 40),
        attendance_condition_hash: hash(env, 50),
        policy_version: 1,
        start_at: 100,
        end_at: 1_000,
        reason_hash: hash(env, 60),
        expected_version: 0,
    }
}

#[test]
fn configure_update_cancel_lifecycle() {
    let env = Env::default();
    let (client, _admin, payer, tenant) = setup(&env);
    let req = base_request(&env);
    let request_id = hash(&env, 99);

    let created = client.configure_schedule(&payer, &tenant, &request_id, &req);
    assert_eq!(created.version, 1);
    assert_eq!(created.state, ScheduleState::Active);
    assert_eq!(created.amount, 1_000);

    let mut upd = req.clone();
    upd.amount = 1_200;
    upd.reason_hash = hash(&env, 61);
    let updated = client.update_schedule(&payer, &tenant, &req.schedule_id, &hash(&env, 100), &upd, &1);
    assert_eq!(updated.version, 2);
    assert_eq!(updated.amount, 1_200);

    let cancelled = client.cancel_schedule(
        &payer,
        &tenant,
        &req.schedule_id,
        &hash(&env, 101),
        &hash(&env, 70),
        &2,
    );
    assert_eq!(cancelled.state, ScheduleState::Cancelled);
    assert_eq!(cancelled.version, 3);
}

#[test]
fn replay_is_idempotent_and_conflict_is_rejected() {
    let env = Env::default();
    let (client, _admin, payer, tenant) = setup(&env);
    let req = base_request(&env);
    let request_id = hash(&env, 99);

    let first = client.configure_schedule(&payer, &tenant, &request_id, &req);
    let replay = client.configure_schedule(&payer, &tenant, &request_id, &req);
    assert_eq!(first, replay);

    let mut different = req.clone();
    different.amount = 2_000;
    let err = client
        .try_configure_schedule(&payer, &tenant, &request_id, &different)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ContractError::RequestConflict);
}

#[test]
fn denies_unauthorized_and_wrong_version() {
    let env = Env::default();
    let (client, _admin, _payer, tenant) = setup(&env);
    let stranger = Address::generate(&env);
    let req = base_request(&env);

    let err = client
        .try_configure_schedule(&stranger, &tenant, &hash(&env, 1), &req)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ContractError::Unauthorized);

    let (client2, _admin2, payer2, tenant2) = setup(&env);
    let mut bad = base_request(&env);
    bad.expected_version = 1;
    let err2 = client2
        .try_configure_schedule(&payer2, &tenant2, &hash(&env, 2), &bad)
        .unwrap_err()
        .unwrap();
    assert_eq!(err2, ContractError::VersionConflict);
}

#[test]
fn rejects_invalid_terms_and_state_transitions() {
    let env = Env::default();
    let (client, _admin, payer, tenant) = setup(&env);
    let mut bad = base_request(&env);
    bad.amount = 0;
    let err = client
        .try_configure_schedule(&payer, &tenant, &hash(&env, 1), &bad)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ContractError::InvalidAmount);

    let req = base_request(&env);
    client.configure_schedule(&payer, &tenant, &hash(&env, 2), &req);
    client.cancel_schedule(&payer, &tenant, &req.schedule_id, &hash(&env, 3), &hash(&env, 9), &1);
    // cannot update cancelled
    let err2 = client
        .try_update_schedule(&payer, &tenant, &req.schedule_id, &hash(&env, 4), &req, &2)
        .unwrap_err()
        .unwrap();
    assert_eq!(err2, ContractError::InvalidState);
}

#[test]
fn tenant_boundary_is_enforced_by_key() {
    let env = Env::default();
    let (client, _admin, payer, tenant) = setup(&env);
    let other_tenant = BytesN::from_array(&env, &[2u8; 32]);
    let req = base_request(&env);
    client.configure_schedule(&payer, &tenant, &hash(&env, 1), &req);
    let err = client
        .try_get_schedule(&other_tenant, &req.schedule_id)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, ContractError::NotFound);
}
