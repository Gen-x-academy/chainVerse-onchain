#![cfg(test)]
use super::*;
use soroban_sdk::{testutils::Address as _, Address, BytesN, Env};

fn id(env: &Env, n: u8) -> BytesN<32> {
    let mut b = [0u8; 32];
    b[0] = n;
    BytesN::from_array(env, &b)
}

fn setup() -> (Env, CareerOfferTermsApprovalContractClient<'static>, Address, Address, BytesN<32>, BytesN<32>) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(CareerOfferTermsApprovalContract, ());
    let client = CareerOfferTermsApprovalContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let hiring = Address::generate(&env);
    let tenant = id(&env, 1);
    let offer = id(&env, 2);
    client.initialize(&admin);
    client.grant_role(&admin, &tenant, &hiring, &Role::Hiring);
    (env, client, admin, hiring, tenant, offer)
}

#[test]
fn submit_approve_and_replay_is_idempotent() {
    let (env, client, admin, hiring, tenant, offer) = setup();
    let comp = Address::generate(&env);
    let fin = Address::generate(&env);
    let legal = Address::generate(&env);
    let exec = Address::generate(&env);
    client.grant_role(&admin, &tenant, &comp, &Role::Compensation);
    client.grant_role(&admin, &tenant, &fin, &Role::Finance);
    client.grant_role(&admin, &tenant, &legal, &Role::Legal);
    client.grant_role(&admin, &tenant, &exec, &Role::Executive);

    let v = client.submit_terms(&hiring, &tenant, &offer, &id(&env, 9), &id(&env, 8), &id(&env, 100), &id(&env, 101), &0);
    assert_eq!(v, 1);
    // replay same request
    let v2 = client.submit_terms(&hiring, &tenant, &offer, &id(&env, 9), &id(&env, 8), &id(&env, 100), &id(&env, 101), &0);
    assert_eq!(v2, 1);

    client.approve_terms(&hiring, &tenant, &offer, &Role::Hiring, &id(&env, 110), &id(&env, 111), &1);
    client.approve_terms(&comp, &tenant, &offer, &Role::Compensation, &id(&env, 112), &id(&env, 113), &1);
    client.approve_terms(&fin, &tenant, &offer, &Role::Finance, &id(&env, 114), &id(&env, 115), &1);
    client.approve_terms(&legal, &tenant, &offer, &Role::Legal, &id(&env, 116), &id(&env, 117), &1);
    let mask = client.approve_terms(&exec, &tenant, &offer, &Role::Executive, &id(&env, 118), &id(&env, 119), &1);
    assert_eq!(mask, ALL_APPROVALS_MASK);
    let terms = client.get_terms(&tenant, &offer);
    assert_eq!(terms.state, TermsState::Approved);
    assert_eq!(terms.version, 1);
}

#[test]
fn material_change_bumps_version_and_resets_approvals() {
    let (env, client, _admin, hiring, tenant, offer) = setup();
    client.submit_terms(&hiring, &tenant, &offer, &id(&env, 9), &id(&env, 8), &id(&env, 100), &id(&env, 101), &0);
    // material change (new terms hash) creates v2 and resets approvals
    let v2 = client.submit_terms(&hiring, &tenant, &offer, &id(&env, 10), &id(&env, 8), &id(&env, 102), &id(&env, 103), &1);
    assert_eq!(v2, 2);
    let terms = client.get_terms(&tenant, &offer);
    assert_eq!(terms.state, TermsState::PendingApproval);
    assert_eq!(terms.approvals_mask, 0);
    assert_eq!(terms.version, 2);
}

#[test]
#[should_panic]
fn stale_version_rejected() {
    let (env, client, _admin, hiring, tenant, offer) = setup();
    client.submit_terms(&hiring, &tenant, &offer, &id(&env, 9), &id(&env, 8), &id(&env, 100), &id(&env, 101), &0);
    // wrong expected version
    client.submit_terms(&hiring, &tenant, &offer, &id(&env, 10), &id(&env, 8), &id(&env, 102), &id(&env, 103), &0);
}

#[test]
#[should_panic]
fn unauthorized_cannot_submit() {
    let (env, client, _admin, _hiring, tenant, offer) = setup();
    let stranger = Address::generate(&env);
    client.submit_terms(&stranger, &tenant, &offer, &id(&env, 9), &id(&env, 8), &id(&env, 100), &id(&env, 101), &0);
}
