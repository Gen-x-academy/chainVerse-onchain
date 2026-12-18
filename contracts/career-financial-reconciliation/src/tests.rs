use super::*;
use soroban_sdk::{testutils::Address as _, BytesN, Env};

fn setup(env: &Env) -> (CareerFinancialReconciliationClient<'_>, Address, Address) {
    env.mock_all_auths();
    let id = env.register(CareerFinancialReconciliation, ());
    let client = CareerFinancialReconciliationClient::new(env, &id);
    let admin = Address::generate(env);
    let op = Address::generate(env);
    client.initialize(&admin);
    client.set_operator(&admin, &op, &true);
    (client, admin, op)
}

fn b32(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

#[test]
fn open_and_resolve_reconciliation_run() {
    let env = Env::default();
    let (client, _, op) = setup(&env);
    let tenant = b32(&env, 1);
    let run_id = b32(&env, 2);
    let run = client.open_run(&op, &tenant, &run_id, &b32(&env, 3), &b32(&env, 4), &0);
    assert_eq!(run.status, ReconciliationStatus::Open);
    assert_eq!(run.version, 1);

    let matched = client.resolve_run(
        &op,
        &tenant,
        &run_id,
        &ReconciliationStatus::Matched,
        &b32(&env, 0),
        &1,
    );
    assert_eq!(matched.status, ReconciliationStatus::Matched);
    assert_eq!(matched.version, 2);
}

#[test]
fn deny_by_default_and_version_conflict() {
    let env = Env::default();
    let (client, _, op) = setup(&env);
    let stranger = Address::generate(&env);
    let tenant = b32(&env, 1);
    let run_id = b32(&env, 2);

    let err = client
        .try_open_run(&stranger, &tenant, &run_id, &b32(&env, 3), &b32(&env, 4), &0)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::Unauthorized);

    client.open_run(&op, &tenant, &run_id, &b32(&env, 3), &b32(&env, 4), &0);
    let conflict = client
        .try_open_run(&op, &tenant, &b32(&env, 9), &b32(&env, 3), &b32(&env, 4), &0)
        .unwrap_err()
        .unwrap();
    assert_eq!(conflict, Error::VersionConflict);
}

#[test]
fn mismatch_is_resumable_and_idempotent() {
    let env = Env::default();
    let (client, _, op) = setup(&env);
    let tenant = b32(&env, 1);
    let run_id = b32(&env, 2);
    client.open_run(&op, &tenant, &run_id, &b32(&env, 3), &b32(&env, 4), &0);
    let mismatch = client.resolve_run(
        &op,
        &tenant,
        &run_id,
        &ReconciliationStatus::Mismatch,
        &b32(&env, 7),
        &1,
    );
    assert_eq!(mismatch.status, ReconciliationStatus::Mismatch);
    // same mismatch report is idempotent (no duplicate transition)
    let again = client.resolve_run(
        &op,
        &tenant,
        &run_id,
        &ReconciliationStatus::Mismatch,
        &b32(&env, 7),
        &2,
    );
    assert_eq!(again.status, ReconciliationStatus::Mismatch);
    assert_eq!(again.version, 2);

    let resolved = client.resolve_run(
        &op,
        &tenant,
        &run_id,
        &ReconciliationStatus::Resolved,
        &b32(&env, 7),
        &2,
    );
    assert_eq!(resolved.status, ReconciliationStatus::Resolved);
}

#[test]
fn invalid_transition_rejected() {
    let env = Env::default();
    let (client, _, op) = setup(&env);
    let tenant = b32(&env, 1);
    let run_id = b32(&env, 2);
    client.open_run(&op, &tenant, &run_id, &b32(&env, 3), &b32(&env, 4), &0);
    let err = client
        .try_resolve_run(
            &op,
            &tenant,
            &run_id,
            &ReconciliationStatus::Resolved,
            &b32(&env, 0),
            &1,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::InvalidState);
}
