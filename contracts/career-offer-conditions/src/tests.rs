#![cfg(test)]
use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

fn id(env: &Env, n: u8) -> BytesN<32> { let mut b=[0u8;32]; b[0]=n; BytesN::from_array(env,&b) }
fn setup() -> (Env, CareerOfferConditionsContractClient<'static>, Address, Address, Address, BytesN<32>, BytesN<32>, BytesN<32>) {
    let env=Env::default(); env.mock_all_auths();
    let cid = env.register(CareerOfferConditionsContract, ());
    let client = CareerOfferConditionsContractClient::new(&env,&cid);
    let admin=Address::generate(&env); let hiring=Address::generate(&env); let candidate=Address::generate(&env);
    let tenant=id(&env,1); let offer=id(&env,2); let cond=id(&env,3);
    client.initialize(&admin);
    client.grant_role(&admin,&tenant,&hiring,&Role::Hiring);
    client.grant_role(&admin,&tenant,&candidate,&Role::Candidate);
    (env,client,admin,hiring,candidate,tenant,offer,cond)
}

#[test]
fn condition_lifecycle_consent_and_satisfy() {
    let (env, client, admin, hiring, candidate, tenant, offer, cond) = setup();
    let compliance = Address::generate(&env);
    client.grant_role(&admin,&tenant,&compliance,&Role::Compliance);
    env.ledger().with_mut(|l| l.timestamp = 10);
    client.create_condition(&hiring,&tenant,&offer,&cond,&ConditionKind::Background,&100,&id(&env,9),&id(&env,50),&id(&env,51));
    // replay idempotent
    client.create_condition(&hiring,&tenant,&offer,&cond,&ConditionKind::Background,&100,&id(&env,9),&id(&env,50),&id(&env,51));
    let c = client.get_condition(&tenant,&offer,&cond);
    assert_eq!(c.status, ConditionStatus::PendingConsent);
    client.record_consent(&candidate,&tenant,&offer,&cond,&id(&env,77),&id(&env,52),&id(&env,53),&1);
    let c = client.get_condition(&tenant,&offer,&cond);
    assert_eq!(c.status, ConditionStatus::Active);
    assert_eq!(c.version, 2);
    client.update_status(&compliance,&tenant,&offer,&cond,&ConditionStatus::InReview,&id(&env,88),&id(&env,8),&id(&env,54),&id(&env,55),&2);
    client.update_status(&compliance,&tenant,&offer,&cond,&ConditionStatus::Satisfied,&id(&env,89),&id(&env,7),&id(&env,56),&id(&env,57),&3);
    let c = client.get_condition(&tenant,&offer,&cond);
    assert_eq!(c.status, ConditionStatus::Satisfied);
    assert_eq!(c.evidence_hash, id(&env,89)); // restricted evidence hash only
}

#[test]
#[should_panic]
fn invalid_transition_rejected() {
    let (env, client, _admin, hiring, candidate, tenant, offer, cond) = setup();
    env.ledger().with_mut(|l| l.timestamp = 10);
    client.create_condition(&hiring,&tenant,&offer,&cond,&ConditionKind::Credential,&100,&id(&env,9),&id(&env,50),&id(&env,51));
    // cannot go straight to Satisfied without consent/active
    client.update_status(&hiring,&tenant,&offer,&cond,&ConditionStatus::Satisfied,&id(&env,88),&id(&env,8),&id(&env,54),&id(&env,55),&1);
}

#[test]
#[should_panic]
fn unauthorized_consent_rejected() {
    let (env, client, _admin, hiring, _candidate, tenant, offer, cond) = setup();
    env.ledger().with_mut(|l| l.timestamp = 10);
    client.create_condition(&hiring,&tenant,&offer,&cond,&ConditionKind::Document,&100,&id(&env,9),&id(&env,50),&id(&env,51));
    let stranger = Address::generate(&env);
    client.record_consent(&stranger,&tenant,&offer,&cond,&id(&env,77),&id(&env,52),&id(&env,53),&1);
}
