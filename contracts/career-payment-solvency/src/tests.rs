use super::*;
use soroban_sdk::{testutils::Address as _, BytesN, Env};

fn setup(env: &Env) -> (CareerPaymentSolvencyClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerPaymentSolvency, ());
    let client = CareerPaymentSolvencyClient::new(env, &id);
    let admin = Address::generate(env);
    let op = Address::generate(env);
    client.initialize(&admin);
    client.set_operator(&admin, &op, &true);
    (client, op)
}
fn b32(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

#[test]
fn enforces_solvency_invariant() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let (tenant, asset) = (b32(&env, 1), b32(&env, 2));
    // hold 100: held=100, available=100
    let l = client.apply_mutation(&op, &tenant, &asset, &b32(&env, 10), &100, &0, &0, &0, &100, &0);
    assert_eq!(l.held, 100);
    assert_eq!(l.available, 100);
    // reserve 30 for release: held unchanged, pending_release+30, available-30
    let l = client.apply_mutation(&op, &tenant, &asset, &b32(&env, 11), &0, &30, &0, &0, &-30, &1);
    assert_eq!(l.pending_release, 30);
    assert_eq!(l.available, 70);
    assert_eq!(l.held, l.pending_release + l.pending_refund + l.fees_reserved + l.available);
}

#[test]
fn rejects_insolvent_or_negative_mutation() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let (tenant, asset) = (b32(&env, 1), b32(&env, 2));
    client.apply_mutation(&op, &tenant, &asset, &b32(&env, 10), &100, &0, &0, &0, &100, &0);
    // would make available negative
    let err = client.try_apply_mutation(&op, &tenant, &asset, &b32(&env, 11), &0, &0, &0, &0, &-101, &1).unwrap_err().unwrap();
    assert_eq!(err, Error::AmountInvalid);
    // buckets non-negative but invariant broken (held != sum)
    let err = client.try_apply_mutation(&op, &tenant, &asset, &b32(&env, 12), &0, &10, &0, &0, &0, &1).unwrap_err().unwrap();
    assert_eq!(err, Error::Insolvent);
}

#[test]
fn deny_by_default_version_conflict_and_idempotent() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let stranger = Address::generate(&env);
    let (tenant, asset) = (b32(&env, 1), b32(&env, 2));
    let err = client.try_apply_mutation(&stranger, &tenant, &asset, &b32(&env, 10), &100, &0, &0, &0, &100, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);

    let first = client.apply_mutation(&op, &tenant, &asset, &b32(&env, 10), &100, &0, &0, &0, &100, &0);
    // replay same action_id is idempotent (no duplicate mutation)
    let replay = client.apply_mutation(&op, &tenant, &asset, &b32(&env, 10), &100, &0, &0, &0, &100, &0);
    assert_eq!(first, replay);
    let ledger = client.get_ledger(&tenant, &asset).unwrap();
    assert_eq!(ledger.held, 100);

    // stale version rejected
    let err = client.try_apply_mutation(&op, &tenant, &asset, &b32(&env, 11), &0, &1, &0, &0, &-1, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::VersionConflict);
}
