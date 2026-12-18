#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, testutils::Ledger, Address, BytesN, Env};

fn setup(env: &Env) -> (CareerStipendFundingIntentsClient<'_>, Address, BytesN<32>) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let employer = Address::generate(env);
    let tenant = BytesN::from_array(env, &[1u8; 32]);
    let client = CareerStipendFundingIntentsClient::new(env, &env.register(CareerStipendFundingIntents, ()));
    client.initialize(&admin);
    client.grant_role(&admin, &tenant, &employer, &Role::Employer);
    (client, employer, tenant)
}

fn h(env: &Env, b: u8) -> BytesN<32> { BytesN::from_array(env, &[b; 32]) }

fn req(env: &Env) -> CreateFundingIntentRequest {
    CreateFundingIntentRequest {
        intent_id: h(env, 10),
        schedule_id: h(env, 20),
        placement_id: h(env, 30),
        asset: h(env, 40),
        amount: 5000,
        release_conditions_hash: h(env, 50),
        expires_at: 1_000,
        reason_hash: h(env, 60),
        expected_version: 0,
    }
}

#[test]
fn create_cancel_lifecycle() {
    let env = Env::default();
    env.ledger().set_timestamp(10);
    let (client, employer, tenant) = setup(&env);
    let created = client.create_funding_intent(&employer, &tenant, &h(&env, 1), &req(&env));
    assert_eq!(created.version, 1);
    assert_eq!(created.state, IntentState::Pending);
    let cancelled = client.cancel_intent(&employer, &tenant, &created.intent_id, &h(&env, 2), &h(&env, 7), &1);
    assert_eq!(cancelled.state, IntentState::Cancelled);
    assert_eq!(cancelled.version, 2);
}

#[test]
fn replay_idempotent_conflict_rejected() {
    let env = Env::default();
    env.ledger().set_timestamp(10);
    let (client, employer, tenant) = setup(&env);
    let r = req(&env);
    let a = client.create_funding_intent(&employer, &tenant, &h(&env, 1), &r);
    let b = client.create_funding_intent(&employer, &tenant, &h(&env, 1), &r);
    assert_eq!(a, b);
    let mut bad = r.clone();
    bad.amount = 999;
    let err = client.try_create_funding_intent(&employer, &tenant, &h(&env, 1), &bad).unwrap_err().unwrap();
    assert_eq!(err, ContractError::RequestConflict);
}

#[test]
fn rejects_unauthorized_invalid_terms_and_stale_version() {
    let env = Env::default();
    env.ledger().set_timestamp(10);
    let (client, _employer, tenant) = setup(&env);
    let stranger = Address::generate(&env);
    let err = client.try_create_funding_intent(&stranger, &tenant, &h(&env, 1), &req(&env)).unwrap_err().unwrap();
    assert_eq!(err, ContractError::Unauthorized);

    let (client2, employer2, tenant2) = setup(&env);
    let mut bad = req(&env);
    bad.amount = 0;
    let err2 = client2.try_create_funding_intent(&employer2, &tenant2, &h(&env, 2), &bad).unwrap_err().unwrap();
    assert_eq!(err2, ContractError::InvalidAmount);

    let mut expired = req(&env);
    expired.expires_at = 5;
    let err3 = client2.try_create_funding_intent(&employer2, &tenant2, &h(&env, 3), &expired).unwrap_err().unwrap();
    assert_eq!(err3, ContractError::InvalidExpiry);

    let mut stale = req(&env);
    stale.expected_version = 1;
    let err4 = client2.try_create_funding_intent(&employer2, &tenant2, &h(&env, 4), &stale).unwrap_err().unwrap();
    assert_eq!(err4, ContractError::VersionConflict);
}
