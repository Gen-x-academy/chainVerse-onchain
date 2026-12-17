#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, testutils::Ledger, Address, BytesN, Env};

fn setup(env: &Env) -> (CareerStipendReleasesClient<'_>, Address, BytesN<32>) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let finance = Address::generate(env);
    let tenant = BytesN::from_array(env, &[1u8; 32]);
    let client = CareerStipendReleasesClient::new(env, &env.register(CareerStipendReleases, ()));
    client.initialize(&admin);
    client.grant_role(&admin, &tenant, &finance, &Role::FinanceAdmin);
    (client, finance, tenant)
}

fn h(env: &Env, b: u8) -> BytesN<32> { BytesN::from_array(env, &[b; 32]) }

fn sched_req(env: &Env) -> ScheduleReleaseRequest {
    ScheduleReleaseRequest {
        release_id: h(env, 10),
        schedule_id: h(env, 20),
        confirmation_id: h(env, 30),
        installment_no: 1,
        amount: 500,
        release_at: 100,
        challenge_end: 150,
        condition_hash: h(env, 40),
        reason_hash: h(env, 50),
        expected_version: 0,
    }
}

#[test]
fn schedule_and_release_happy_path() {
    let env = Env::default();
    env.ledger().set_timestamp(10);
    let (client, finance, tenant) = setup(&env);
    let scheduled = client.schedule_release(&finance, &tenant, &h(&env, 1), &sched_req(&env));
    assert_eq!(scheduled.state, ReleaseState::Scheduled);

    env.ledger().set_timestamp(200);
    let released = client.release_installment(
        &finance,
        &tenant,
        &scheduled.release_id,
        &h(&env, 2),
        &h(&env, 40),
        &true,
        &h(&env, 60),
        &1,
    );
    assert_eq!(released.state, ReleaseState::Released);
    assert_eq!(released.version, 2);
    assert_eq!(released.released_at, 200);
}

#[test]
fn rejects_early_challenge_open_condition_mismatch_and_unavailable() {
    let env = Env::default();
    env.ledger().set_timestamp(10);
    let (client, finance, tenant) = setup(&env);
    let scheduled = client.schedule_release(&finance, &tenant, &h(&env, 1), &sched_req(&env));

    // too early
    let err = client.try_release_installment(&finance, &tenant, &scheduled.release_id, &h(&env, 2), &h(&env, 40), &true, &h(&env, 60), &1).unwrap_err().unwrap();
    assert_eq!(err, ContractError::TimeNotReached);

    // challenge window still open
    env.ledger().set_timestamp(120);
    let err2 = client.try_release_installment(&finance, &tenant, &scheduled.release_id, &h(&env, 3), &h(&env, 40), &true, &h(&env, 60), &1).unwrap_err().unwrap();
    assert_eq!(err2, ContractError::ChallengeWindowOpen);

    // condition mismatch
    env.ledger().set_timestamp(200);
    let err3 = client.try_release_installment(&finance, &tenant, &scheduled.release_id, &h(&env, 4), &h(&env, 99), &true, &h(&env, 60), &1).unwrap_err().unwrap();
    assert_eq!(err3, ContractError::ConditionMismatch);

    // not available
    let err4 = client.try_release_installment(&finance, &tenant, &scheduled.release_id, &h(&env, 5), &h(&env, 40), &false, &h(&env, 60), &1).unwrap_err().unwrap();
    assert_eq!(err4, ContractError::NotAvailable);
}

#[test]
fn replay_idempotent_and_unauthorized_denied() {
    let env = Env::default();
    env.ledger().set_timestamp(10);
    let (client, finance, tenant) = setup(&env);
    let scheduled = client.schedule_release(&finance, &tenant, &h(&env, 1), &sched_req(&env));
    env.ledger().set_timestamp(200);
    let a = client.release_installment(&finance, &tenant, &scheduled.release_id, &h(&env, 2), &h(&env, 40), &true, &h(&env, 60), &1);
    let b = client.release_installment(&finance, &tenant, &scheduled.release_id, &h(&env, 2), &h(&env, 40), &true, &h(&env, 60), &1);
    assert_eq!(a, b);

    let stranger = Address::generate(&env);
    let err = client.try_schedule_release(&stranger, &tenant, &h(&env, 9), &sched_req(&env)).unwrap_err().unwrap();
    assert_eq!(err, ContractError::Unauthorized);
}
