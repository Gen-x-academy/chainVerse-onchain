use super::*;
use soroban_sdk::testutils::{Address as _, Ledger as _};

fn setup(env: &Env) -> (CapstoneSettlementControlsClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CapstoneSettlementControls, ());
    let client = CapstoneSettlementControlsClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn tranches_respect_cap_and_disputes_freeze_one_tranche() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.configure_milestone(&Address::generate(&env), &id(&env, 1), &100, &10);
    client.accept_tranche(&op, &id(&env, 1), &id(&env, 2), &60);
    client.accept_tranche(&op, &id(&env, 1), &id(&env, 2), &60);
    client.accept_tranche(&op, &id(&env, 1), &id(&env, 3), &40);
    assert_eq!(
        client.try_accept_tranche(&op, &id(&env, 1), &id(&env, 4), &1),
        Err(Ok(Error::CapExceeded))
    );
    client.dispute_tranche(&id(&env, 1), &id(&env, 2));
    env.ledger().with_mut(|l| l.timestamp += 10);
    assert_eq!(client.finalize_tranche(&op, &id(&env, 1), &id(&env, 3)), 60);
}

#[test]
fn allocation_sums_exactly() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.create_pool(&op, &id(&env, 1), &3);
    for _ in 0..3 {
        client.contribute(&Address::generate(&env), &id(&env, 1), &1, &id(&env, 0));
    }
    let parts = client.allocate(&id(&env, 1), &2);
    assert_eq!(parts.iter().sum::<i128>(), 2);
}

#[test]
fn unanswered_claim_waits_for_window() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let debtor = Address::generate(&env);
    client.open_claim(
        &op,
        &id(&env, 1),
        &debtor,
        &id(&env, 2),
        &id(&env, 3),
        &50,
        &10,
    );
    assert_eq!(
        client.try_decide_claim(&op, &id(&env, 1), &10),
        Err(Ok(Error::TooEarly))
    );
}
