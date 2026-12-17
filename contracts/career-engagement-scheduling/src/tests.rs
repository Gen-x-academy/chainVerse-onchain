use super::*;
use soroban_sdk::testutils::Address as _;

fn setup(env: &Env) -> (CareerEngagementSchedulingClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerEngagementScheduling, ());
    let client = CareerEngagementSchedulingClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn confirmed_slots_cannot_be_double_booked() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let window = Window {
        start: 100,
        end: 200,
    };
    client.book(&op, &Address::generate(&env), &id(&env, 1), &window);
    client.confirm_booking(&id(&env, 1));
    assert_eq!(
        client.try_book(&op, &Address::generate(&env), &id(&env, 2), &window),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn unpublished_content_is_hidden() {
    let env = Env::default();
    let (client, op) = setup(&env);
    assert!(client.is_published(&id(&env, 1)));
    client.moderate(&op, &id(&env, 1), &true, &id(&env, 2), &0);
    assert!(!client.is_published(&id(&env, 1)));
}
