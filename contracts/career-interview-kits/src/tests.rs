use super::*;
use soroban_sdk::testutils::Address as _;

fn setup(env: &Env) -> (CareerInterviewKitsClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerInterviewKits, ());
    let client = CareerInterviewKitsClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}
use soroban_sdk::vec;

fn interview(env: &Env, interviewer: &Address) -> Interview {
    Interview {
        candidate: Address::generate(env),
        interviewers: vec![env, interviewer.clone()],
        application_version: 1,
        instructions_hash: id(env, 9),
        starts_at: 100,
        ends_at: 200,
        cancelled: false,
    }
}

#[test]
fn access_is_limited_and_revoked_on_cancel() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let interviewer = Address::generate(&env);
    client.schedule(&op, &id(&env, 1), &interview(&env, &interviewer));
    assert_eq!(client.access(&interviewer, &id(&env, 1)), id(&env, 9));
    assert_eq!(
        client.try_access(&Address::generate(&env), &id(&env, 1)),
        Err(Ok(Error::Unauthorized))
    );
    client.cancel(&op, &id(&env, 1));
    assert_eq!(
        client.try_access(&interviewer, &id(&env, 1)),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn kit_versions_are_checked() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.publish_kit(&op, &id(&env, 1), &0, &id(&env, 2));
    assert_eq!(
        client.try_publish_kit(&op, &id(&env, 1), &0, &id(&env, 3)),
        Err(Ok(Error::VersionConflict))
    );
}
