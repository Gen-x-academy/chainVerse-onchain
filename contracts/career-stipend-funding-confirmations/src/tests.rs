#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, Address, BytesN, Env};

fn setup(env: &Env) -> (CareerStipendFundingConfirmationsClient<'_>, Address, BytesN<32>) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let finance = Address::generate(env);
    let tenant = BytesN::from_array(env, &[1u8; 32]);
    let client = CareerStipendFundingConfirmationsClient::new(env, &env.register(CareerStipendFundingConfirmations, ()));
    client.initialize(&admin);
    client.grant_role(&admin, &tenant, &finance, &Role::FinanceAdmin);
    (client, finance, tenant)
}

fn h(env: &Env, b: u8) -> BytesN<32> { BytesN::from_array(env, &[b; 32]) }

fn req(env: &Env, confirmed: i128) -> ConfirmFundingRequest {
    ConfirmFundingRequest {
        confirmation_id: h(env, 10),
        intent_id: h(env, 20),
        placement_id: h(env, 30),
        asset: h(env, 40),
        destination_commitment: h(env, 50),
        expected_amount: 1000,
        confirmed_amount: confirmed,
        finality_ref_hash: h(env, 60),
        reason_hash: h(env, 70),
        expected_version: 0,
    }
}

#[test]
fn confirms_available_underpaid_overpaid() {
    let env = Env::default();
    let (client, finance, tenant) = setup(&env);
    let ok = client.confirm_funding(&finance, &tenant, &h(&env, 1), &req(&env, 1000));
    assert_eq!(ok.state, FundingState::Available);

    let (client2, finance2, tenant2) = setup(&env);
    let under = client2.confirm_funding(&finance2, &tenant2, &h(&env, 2), &req(&env, 900));
    assert_eq!(under.state, FundingState::Underpaid);

    let (client3, finance3, tenant3) = setup(&env);
    let over = client3.confirm_funding(&finance3, &tenant3, &h(&env, 3), &req(&env, 1100));
    assert_eq!(over.state, FundingState::Overpaid);
}

#[test]
fn replay_idempotent_and_conflict() {
    let env = Env::default();
    let (client, finance, tenant) = setup(&env);
    let r = req(&env, 1000);
    let a = client.confirm_funding(&finance, &tenant, &h(&env, 1), &r);
    let b = client.confirm_funding(&finance, &tenant, &h(&env, 1), &r);
    assert_eq!(a, b);
    let mut bad = r.clone();
    bad.confirmed_amount = 900;
    let err = client.try_confirm_funding(&finance, &tenant, &h(&env, 1), &bad).unwrap_err().unwrap();
    assert_eq!(err, ContractError::RequestConflict);
}

#[test]
fn denies_unauthorized_and_invalid_amount() {
    let env = Env::default();
    let (client, _finance, tenant) = setup(&env);
    let stranger = Address::generate(&env);
    let err = client.try_confirm_funding(&stranger, &tenant, &h(&env, 1), &req(&env, 1000)).unwrap_err().unwrap();
    assert_eq!(err, ContractError::Unauthorized);

    let (client2, finance2, tenant2) = setup(&env);
    let mut bad = req(&env, 1000);
    bad.expected_amount = 0;
    let err2 = client2.try_confirm_funding(&finance2, &tenant2, &h(&env, 2), &bad).unwrap_err().unwrap();
    assert_eq!(err2, ContractError::InvalidAmount);
}
