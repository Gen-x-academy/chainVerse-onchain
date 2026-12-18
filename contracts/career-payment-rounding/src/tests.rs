use super::*;
use soroban_sdk::{testutils::Address as _, BytesN, Env};

fn setup(env: &Env) -> (CareerPaymentRoundingClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerPaymentRounding, ());
    let client = CareerPaymentRoundingClient::new(env, &id);
    let admin = Address::generate(env);
    let op = Address::generate(env);
    client.initialize(&admin);
    client.set_operator(&admin, &op, &true);
    (client, op)
}
fn b32(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

#[test]
fn deterministic_rounding_and_dust_record() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let (tenant, asset) = (b32(&env, 1), b32(&env, 2));
    client.set_policy(&op, &tenant, &asset, &7, &1, &DustDisposition::Treasury, &b32(&env, 9), &0);

    let q = client.quote_allocation(&tenant, &asset, &101, &3);
    assert_eq!(q.per_unit, 33);
    assert_eq!(q.distributed, 99);
    assert_eq!(q.dust, 2);
    assert_eq!(q.disposition, DustDisposition::Treasury);

    let rec = client.record_dust_disposition(&op, &tenant, &asset, &b32(&env, 7), &101, &3);
    assert_eq!(rec.dust, 2);
    // idempotent replay
    let rec2 = client.record_dust_disposition(&op, &tenant, &asset, &b32(&env, 7), &101, &3);
    assert_eq!(rec2.dust, 2);
}

#[test]
fn min_transfer_and_auth_enforced() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let stranger = Address::generate(&env);
    let (tenant, asset) = (b32(&env, 1), b32(&env, 2));
    client.set_policy(&op, &tenant, &asset, &7, &10, &DustDisposition::CarryForward, &b32(&env, 9), &0);

    let err = client.try_quote_allocation(&tenant, &asset, &25, &3).unwrap_err().unwrap();
    assert_eq!(err, Error::BelowMinimum);

    let err = client.try_record_dust_disposition(&stranger, &tenant, &asset, &b32(&env, 1), &30, &3).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
}

#[test]
fn policy_version_conflict_and_invalid_input() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let (tenant, asset) = (b32(&env, 1), b32(&env, 2));
    client.set_policy(&op, &tenant, &asset, &7, &1, &DustDisposition::RefundPayer, &b32(&env, 9), &0);
    let err = client.try_set_policy(&op, &tenant, &asset, &7, &1, &DustDisposition::RefundPayer, &b32(&env, 9), &0).unwrap_err().unwrap();
    assert_eq!(err, Error::VersionConflict);

    // cannot leave value locked in a zero-unit allocation
    let err = client.try_record_dust_disposition(&op, &tenant, &asset, &b32(&env, 5), &10, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
}
