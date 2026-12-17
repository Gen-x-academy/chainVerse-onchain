use super::*;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::vec;

fn setup(env: &Env) -> (CapstoneFinanceIntegrityClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CapstoneFinanceIntegrity, ());
    let client = CapstoneFinanceIntegrityClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn fees_cannot_exceed_the_accepted_cap() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let asset = Address::generate(&env);
    client.set_fee_policy(&op, &asset, &500, &Address::generate(&env));
    let cap = client.accept_intent(
        &Address::generate(&env),
        &id(&env, 1),
        &asset,
        &Address::generate(&env),
        &1_000,
    );
    assert_eq!(cap, 50);
    client.set_fee_policy(&op, &asset, &9_000, &Address::generate(&env));
    assert_eq!(
        client.try_charge_fee(&op, &id(&env, 1), &51),
        Err(Ok(Error::CapExceeded))
    );
}

#[test]
fn dust_goes_to_the_owner() {
    let env = Env::default();
    let (client, _) = setup(&env);
    let parts = client.split_with_dust(&101, &vec![&env, 5_000, 4_999, 1], &1);
    assert_eq!(parts, vec![&env, 51, 50, 0]);
}

#[test]
fn reconciliation_detects_missing_entries() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let asset = Address::generate(&env);
    client.record_entry(&op, &id(&env, 1), &asset, &id(&env, 2));
    client.record_entry(&op, &id(&env, 1), &asset, &id(&env, 3));
    assert!(client.verify_complete(
        &id(&env, 1),
        &asset,
        &vec![&env, id(&env, 2), id(&env, 3)]
    ));
    assert!(!client.verify_complete(&id(&env, 1), &asset, &vec![&env, id(&env, 2)]));
}
