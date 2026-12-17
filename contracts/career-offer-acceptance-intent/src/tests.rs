#![cfg(test)]
use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

fn id(env: &Env, n: u8) -> BytesN<32> { let mut b=[0u8;32]; b[0]=n; BytesN::from_array(env,&b) }

fn setup() -> (Env, CareerOfferAcceptanceIntentContractClient<'static>, Address, Address, BytesN<32>, BytesN<32>) {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerOfferAcceptanceIntentContract, ());
    let client = CareerOfferAcceptanceIntentContractClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let candidate = Address::generate(&env);
    let tenant = id(&env, 1);
    let offer = id(&env, 2);
    client.initialize(&admin);
    client.grant_candidate(&admin, &tenant, &candidate);
    (env, client, admin, candidate, tenant, offer)
}

#[test]
fn records_acceptance_and_replay_is_idempotent() {
    let (env, client, _admin, candidate, tenant, offer) = setup();
    env.ledger().with_mut(|l| l.timestamp = 100);
    client.record_acceptance(&candidate, &tenant, &offer, &id(&env, 9), &1, &id(&env, 7), &200, &id(&env, 55), &id(&env, 56));
    client.record_acceptance(&candidate, &tenant, &offer, &id(&env, 9), &1, &id(&env, 7), &200, &id(&env, 55), &id(&env, 56));
    let got = client.get_acceptance(&tenant, &offer);
    assert_eq!(got.candidate, candidate);
    assert_eq!(got.terms_version, 1);
    assert_eq!(got.state, AcceptanceState::Recorded);
}

#[test]
#[should_panic]
fn expired_offer_rejected() {
    let (env, client, _admin, candidate, tenant, offer) = setup();
    env.ledger().with_mut(|l| l.timestamp = 100);
    client.record_acceptance(&candidate, &tenant, &offer, &id(&env, 9), &1, &id(&env, 7), &100, &id(&env, 55), &id(&env, 56));
}

#[test]
#[should_panic]
fn nonce_reuse_rejected() {
    let (env, client, _admin, candidate, tenant, offer) = setup();
    env.ledger().with_mut(|l| l.timestamp = 100);
    client.record_acceptance(&candidate, &tenant, &offer, &id(&env, 9), &1, &id(&env, 7), &200, &id(&env, 55), &id(&env, 56));
    // different request but same nonce on same offer must fail
    client.record_acceptance(&candidate, &tenant, &offer, &id(&env, 9), &1, &id(&env, 7), &200, &id(&env, 57), &id(&env, 58));
}

#[test]
#[should_panic]
fn unauthorized_candidate_rejected() {
    let (env, client, _admin, _candidate, tenant, offer) = setup();
    let stranger = Address::generate(&env);
    env.ledger().with_mut(|l| l.timestamp = 100);
    client.record_acceptance(&stranger, &tenant, &offer, &id(&env, 9), &1, &id(&env, 7), &200, &id(&env, 55), &id(&env, 56));
}
