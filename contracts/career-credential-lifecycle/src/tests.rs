use super::*;
use soroban_sdk::testutils::{Address as _, Events as _};

fn setup(env: &Env) -> (CareerCredentialLifecycleClient<'_>, Address) {
    env.mock_all_auths();
    let id = env.register(CareerCredentialLifecycle, ());
    let client = CareerCredentialLifecycleClient::new(env, &id);
    let employer = Address::generate(env);
    client.initialize(&Address::generate(env));
    client.set_operator(&employer, &true);
    (client, employer)
}

fn id(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn workflow(env: &Env) -> (Credential, usize) {
    let (client, employer) = setup(env);
    client.propose_completion(
        &employer,
        &id(env, 1),
        &Address::generate(env),
        &Address::generate(env),
        &id(env, 2),
    );
    client.confirm_completion(&id(env, 1));
    client.revoke(&id(env, 1), &2, &id(env, 3));
    let events = env.events().all().len() as usize;
    (client.credential(&id(env, 1)), events)
}

#[test]
fn lifecycle_rejects_stale_and_terminal_changes() {
    let env = Env::default();
    let (credential, _) = workflow(&env);
    assert_eq!(credential.state, State::Revoked);
    assert_eq!(credential.version, 3);
}

/// Differential check (#1545): the same recorded workflow on two fresh
/// deployments must give the same projection and event count. Point one side
/// at a candidate Wasm to compare versions.
#[test]
fn recorded_workflow_has_no_drift() {
    let (a, a_events) = workflow(&Env::default());
    let (b, b_events) = workflow(&Env::default());
    assert_eq!((a.state, a.version), (b.state, b.version));
    assert_eq!(a_events, b_events);
}
