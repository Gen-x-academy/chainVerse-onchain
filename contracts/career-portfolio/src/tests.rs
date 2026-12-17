use super::*;
use soroban_sdk::testutils::Address as _;

fn setup(env: &Env) -> (CareerPortfolioClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerPortfolio, ());
    let client = CareerPortfolioClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}
use soroban_sdk::vec;

#[test]
fn stale_versions_are_rejected() {
    let env = Env::default();
    let (client, _) = setup(&env);
    let owner = Address::generate(&env);
    client.publish_portfolio(&owner, &0, &vec![&env, id(&env, 1)], &id(&env, 2));
    assert_eq!(
        client.try_publish_portfolio(&owner, &0, &vec![&env], &id(&env, 3)),
        Err(Ok(Error::VersionConflict))
    );
}

#[test]
fn visibility_is_deny_by_default_and_revocable() {
    let env = Env::default();
    let (client, _) = setup(&env);
    let (owner, viewer) = (Address::generate(&env), Address::generate(&env));
    assert!(!client.can_view(&owner, &id(&env, 1), &viewer));
    client.set_visibility(&owner, &id(&env, 1), &viewer, &100);
    assert!(client.can_view(&owner, &id(&env, 1), &viewer));
    client.set_visibility(&owner, &id(&env, 1), &viewer, &0);
    assert!(!client.can_view(&owner, &id(&env, 1), &viewer));
}
