use crate::{CareerFraudDetection, ContractError, SignalCategory, SignalStatus};
use soroban_sdk::{testutils::Address as _, Address, Env, String};

fn s(env: &Env, t: &str) -> String {
    String::from_str(env, t)
}

#[test]
fn smoke_raise_resolve() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerFraudDetection, ());
    let client = crate::CareerFraudDetectionClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let detector = Address::generate(&env);
    let reviewer = Address::generate(&env);
    client.init(&admin, &detector, &reviewer);

    client.raise_signal(
        &detector,
        &s(&env, "app-s"),
        &SignalCategory::FakeEmployer,
        &s(&env, "desc"),
        &s(&env, "ev"),
        &60,
    );

    client.resolve_signal(
        &reviewer,
        &s(&env, "app-s"),
        &SignalStatus::Dismissed,
        &s(&env, "false positive"),
    );

    let sum = client.get_signal_summary(&s(&env, "app-s"));
    assert_eq!(sum.status, SignalStatus::Dismissed);
}

#[test]
fn requires_init_before_raise() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerFraudDetection, ());
    let client = crate::CareerFraudDetectionClient::new(&env, &cid);
    let res = client.try_raise_signal(
        &Address::generate(&env),
        &s(&env, "x"),
        &SignalCategory::Other,
        &s(&env, "d"),
        &s(&env, "e"),
        &10,
    );
    assert_eq!(res, Err(Ok(ContractError::NotInitialized)));
}
