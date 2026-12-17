use super::*;
use soroban_sdk::testutils::Address as _;

fn setup(env: &Env) -> (CareerShowcaseReviewClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerShowcaseReview, ());
    let client = CareerShowcaseReviewClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn only_clean_exact_content_is_publishable() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.record_accessibility(&op, &id(&env, 1), &id(&env, 2), &1);
    assert!(!client.publishable(&id(&env, 1), &id(&env, 2)));
    client.record_accessibility(&op, &id(&env, 1), &id(&env, 2), &0);
    assert!(client.publishable(&id(&env, 1), &id(&env, 2)));
    assert!(!client.publishable(&id(&env, 1), &id(&env, 3)));
}

#[test]
fn review_cannot_resolve_without_comment() {
    let env = Env::default();
    let (client, _) = setup(&env);
    client.request_review(
        &Address::generate(&env),
        &id(&env, 1),
        &Address::generate(&env),
        &id(&env, 2),
        &100,
    );
    assert_eq!(
        client.try_resolve_review(&id(&env, 1)),
        Err(Ok(Error::InvalidState))
    );
}
