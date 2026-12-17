use super::*;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::vec;

fn setup(env: &Env) -> (CapstoneVerificationProofsClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CapstoneVerificationProofs, ());
    let client = CapstoneVerificationProofsClient::new(env, &id);
    let operator = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&operator, &true);
    (client, operator)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn revoked_datasets_fail_the_check() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.register_dataset(&op, &id(&env, 1), &id(&env, 2), &id(&env, 3), &op, &1);
    assert!(client.check_dataset(&id(&env, 1), &1, &id(&env, 2)));
    client.revoke_dataset(&op, &id(&env, 1), &1);
    assert!(!client.check_dataset(&id(&env, 1), &1, &id(&env, 2)));
}

#[test]
fn embargo_blocks_early_release_without_quorum() {
    let env = Env::default();
    let (client, op) = setup(&env);
    let approver = Address::generate(&env);
    client.commit_embargo(
        &op,
        &id(&env, 1),
        &id(&env, 2),
        &1_000,
        &vec![&env, approver.clone()],
        &1,
    );
    assert_eq!(client.try_release(&id(&env, 1)), Err(Ok(Error::TooEarly)));
    client.approve_early_release(&approver, &id(&env, 1));
    client.release(&id(&env, 1));
    assert_eq!(
        client.try_release(&id(&env, 1)),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn status_list_rejects_stale_version() {
    let env = Env::default();
    let (client, op) = setup(&env);
    client.publish_status_list(&op, &id(&env, 1), &0, &id(&env, 2));
    assert_eq!(
        client.try_publish_status_list(&op, &id(&env, 1), &0, &id(&env, 3)),
        Err(Ok(Error::VersionConflict))
    );
}
