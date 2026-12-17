#![cfg(test)]
use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

fn id(env: &Env, n: u8) -> BytesN<32> { let mut b=[0u8;32]; b[0]=n; BytesN::from_array(env,&b) }
fn setup() -> (Env, CareerOfferDeclineCounterContractClient<'static>, Address, Address, BytesN<32>, BytesN<32>) {
    let env = Env::default(); env.mock_all_auths();
    let cid = env.register(CareerOfferDeclineCounterContract, ());
    let client = CareerOfferDeclineCounterContractClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let employer = Address::generate(&env);
    let tenant = id(&env,1); let offer=id(&env,2);
    client.initialize(&admin);
    client.grant_role(&admin,&tenant,&employer,&Role::Employer);
    (env, client, admin, employer, tenant, offer)
}

#[test]
fn decline_and_counter_history_append_only() {
    let (env, client, admin, employer, tenant, offer) = setup();
    let candidate = Address::generate(&env);
    client.grant_role(&admin,&tenant,&candidate,&Role::Candidate);
    env.ledger().with_mut(|l| l.timestamp = 10);
    client.record_decline(&candidate,&tenant,&offer,&id(&env,10),&Role::Candidate,&id(&env,9),&id(&env,8),&id(&env,100),&id(&env,101));
    client.record_counterproposal(&candidate,&tenant,&offer,&id(&env,11),&Role::Candidate,&id(&env,7),&id(&env,6),&50,&id(&env,102),&id(&env,103));
    assert_eq!(client.count_entries(&tenant,&offer), 2);
    let d = client.get_entry(&tenant,&offer,&id(&env,10));
    assert_eq!(d.kind, EntryKind::Decline);
    assert_eq!(d.outcome, Outcome::Declined);
    let c = client.get_entry(&tenant,&offer,&id(&env,11));
    assert_eq!(c.kind, EntryKind::CounterProposal);
    assert_eq!(c.outcome, Outcome::Pending);
    // response appends, does not overwrite counter
    client.record_response(&employer,&tenant,&offer,&id(&env,12),&Role::Employer,&id(&env,11),&Outcome::Accepted,&id(&env,5),&id(&env,104),&id(&env,105));
    let c2 = client.get_entry(&tenant,&offer,&id(&env,11));
    assert_eq!(c2.outcome, Outcome::Pending); // original not overwritten
    let r = client.get_entry(&tenant,&offer,&id(&env,12));
    assert_eq!(r.kind, EntryKind::Response);
    assert_eq!(r.outcome, Outcome::Accepted);
}

#[test]
#[should_panic]
fn duplicate_response_rejected() {
    let (env, client, admin, employer, tenant, offer) = setup();
    let candidate = Address::generate(&env);
    client.grant_role(&admin,&tenant,&candidate,&Role::Candidate);
    env.ledger().with_mut(|l| l.timestamp = 10);
    client.record_counterproposal(&candidate,&tenant,&offer,&id(&env,11),&Role::Candidate,&id(&env,7),&id(&env,6),&50,&id(&env,102),&id(&env,103));
    client.record_response(&employer,&tenant,&offer,&id(&env,12),&Role::Employer,&id(&env,11),&Outcome::Accepted,&id(&env,5),&id(&env,104),&id(&env,105));
    client.record_response(&employer,&tenant,&offer,&id(&env,13),&Role::Employer,&id(&env,11),&Outcome::Rejected,&id(&env,5),&id(&env,106),&id(&env,107));
}

#[test]
#[should_panic]
fn unauthorized_role_rejected() {
    let (env, client, _admin, _employer, tenant, offer) = setup();
    let stranger = Address::generate(&env);
    env.ledger().with_mut(|l| l.timestamp = 10);
    client.record_decline(&stranger,&tenant,&offer,&id(&env,10),&Role::Candidate,&id(&env,9),&id(&env,8),&id(&env,100),&id(&env,101));
}
