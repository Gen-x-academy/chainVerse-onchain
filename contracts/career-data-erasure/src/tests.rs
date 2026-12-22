use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger as _},
    Address, BytesN, Env,
};

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn h(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

// ── Full lifecycle ─────────────────────────────────────────────────────────

#[test]
fn full_lifecycle_requested_to_completed() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);

    let r = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r.status, ErasureStatus::Requested);
    assert_eq!(r.version, 1);
    assert_eq!(r.requested_at, NOW);
    assert_eq!(r.subject, subject);

    let p = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(p.status, ErasureStatus::InProgress);
    assert_eq!(p.version, 2);

    let a = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_eq!(a.status, ErasureStatus::InProgress);
    assert_eq!(a.completed_systems, 1);
    assert_eq!(a.version, 3);

    let d = c.complete(&op, &subject, &h(&env, 1), &3);
    assert_eq!(d.status, ErasureStatus::Completed);
    assert_eq!(d.version, 4);

    assert_eq!(c.open_erasures(&subject), 0);
    assert_eq!(c.audit_count(&subject), 4);
}

#[test]
fn retain_path_requested_to_partially_retained() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let r = c.retain(&op, &subject, &h(&env, 1), &h(&env, 0xC0), &1);
    assert_eq!(r.status, ErasureStatus::PartiallyRetained);
    assert_eq!(r.retention_reason_hash, h(&env, 0xC0));
    assert_eq!(c.open_erasures(&subject), 0);
}

#[test]
fn retain_from_in_progress() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let r = c.retain(&op, &subject, &h(&env, 1), &h(&env, 0xC2), &2);
    assert_eq!(r.status, ErasureStatus::PartiallyRetained);
    assert_eq!(c.open_erasures(&subject), 0);
}

#[test]
fn cancel_erasure_by_subject() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 2), &h(&env, 0xA0), &0, &(NOW + DAY));
    let r = c.cancel(&subject, &h(&env, 2));
    assert_eq!(r.status, ErasureStatus::Cancelled);
    assert_eq!(c.open_erasures(&subject), 0);
}

#[test]
fn multiple_system_attestations() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    // 4 systems: drafts, search, portfolio, analytics.
    let a1 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB1), &2);
    let _a2 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB2), &3);
    let _a3 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB3), &4);
    let a4 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB4), &5);
    assert_eq!(a1.completed_systems, 1);
    assert_eq!(a4.completed_systems, 4);
    c.complete(&op, &subject, &h(&env, 1), &6);
    assert_eq!(c.audit_count(&subject), 7);
}

// ── Authorization ──────────────────────────────────────────────────────────

#[test]
fn uninitialized_operator_call_fails_not_initialized() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn non_operator_cannot_drive_workflow() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let stranger = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(
        c.try_mark_in_progress(&stranger, &subject, &h(&env, 1), &1),
        Err(Ok(Error::Unauthorized))
    );
    assert_eq!(
        c.try_complete(&stranger, &subject, &h(&env, 1), &2),
        Err(Ok(Error::Unauthorized))
    );
    assert_eq!(
        c.try_retain(&stranger, &subject, &h(&env, 1), &h(&env, 0xC0), &1),
        Err(Ok(Error::Unauthorized))
    );
}

#[test]
fn revoked_operator_blocked() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.set_operator(&admin, &op, &false);
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &1),
        Err(Ok(Error::Unauthorized))
    );
}

#[test]
fn double_initialize_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(c.try_initialize(&admin), Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn wrong_admin_cannot_set_operator() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let impostor = Address::generate(&env);
    let op = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(
        c.try_set_operator(&impostor, &op, &true),
        Err(Ok(Error::Unauthorized))
    );
}

// ── Idempotency / replay resistance ───────────────────────────────────────

#[test]
fn duplicate_request_idempotent_no_new_event() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    let r1 = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let r2 = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r1.version, r2.version);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_mark_in_progress_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let p1 = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let p2 = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(p1.version, p2.version);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_attest_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let a1 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    let a2 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_eq!(a1.version, a2.version);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_complete_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let d1 = c.complete(&op, &subject, &h(&env, 1), &2);
    let d2 = c.complete(&op, &subject, &h(&env, 1), &2);
    assert_eq!(d1.version, d2.version);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_retain_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let r1 = c.retain(&op, &subject, &h(&env, 1), &h(&env, 0xC0), &1);
    let r2 = c.retain(&op, &subject, &h(&env, 1), &h(&env, 0xC0), &1);
    assert_eq!(r1.version, r2.version);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_cancel_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let c1 = c.cancel(&subject, &h(&env, 1));
    let c2 = c.cancel(&subject, &h(&env, 1));
    assert_eq!(c1.version, c2.version);
    assert_eq!(env.events().all().len(), 0);
}

// ── Nonce ──────────────────────────────────────────────────────────────────

#[test]
fn nonce_advances_per_request_and_replay_blocked() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(c.next_nonce(&subject), 0);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(c.next_nonce(&subject), 1);
    // Replay nonce=0 blocked.
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 2), &h(&env, 0xA0), &0, &(NOW + DAY)),
        Err(Ok(Error::BadNonce))
    );
    // Correct nonce=1 passes.
    c.request_erasure(&subject, &h(&env, 2), &h(&env, 0xA0), &1, &(NOW + DAY));
    assert_eq!(c.next_nonce(&subject), 2);
}

#[test]
fn wrong_nonce_at_first_request_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &3, &(NOW + DAY)),
        Err(Ok(Error::BadNonce))
    );
}

// ── State transition guards ────────────────────────────────────────────────

#[test]
fn stale_version_on_progress_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // current version is 1; expected_version=0 is stale.
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &0),
        Err(Ok(Error::VersionConflict))
    );
}

#[test]
fn stale_version_on_attest_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    // Current version is 2; sending expected=1 is stale.
    assert_eq!(
        c.try_attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &1),
        Err(Ok(Error::VersionConflict))
    );
}

#[test]
fn attest_in_requested_state_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(
        c.try_attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &1),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn complete_in_requested_state_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(
        c.try_complete(&op, &subject, &h(&env, 1), &1),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn terminal_completed_blocks_further_progress() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    c.complete(&op, &subject, &h(&env, 1), &2);
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &3),
        Err(Ok(Error::InvalidState))
    );
    assert_eq!(
        c.try_cancel(&subject, &h(&env, 1)),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn retain_on_completed_refuses() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    c.complete(&op, &subject, &h(&env, 1), &2);
    assert_eq!(
        c.try_retain(&op, &subject, &h(&env, 1), &h(&env, 0xC0), &3),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn attest_with_zero_system_hash_invalid() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let zero = BytesN::from_array(&env, &[0u8; 32]);
    assert_eq!(
        c.try_attest(&op, &subject, &h(&env, 1), &zero, &2),
        Err(Ok(Error::InvalidInput))
    );
}

#[test]
fn retain_with_zero_reason_hash_invalid() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let zero = BytesN::from_array(&env, &[0u8; 32]);
    assert_eq!(
        c.try_retain(&op, &subject, &h(&env, 1), &zero, &1),
        Err(Ok(Error::InvalidInput))
    );
}

// ── Expiry ─────────────────────────────────────────────────────────────────

#[test]
fn past_expires_at_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &NOW),
        Err(Ok(Error::Expired))
    );
}

#[test]
fn too_far_future_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(
        c.try_request_erasure(
            &subject,
            &h(&env, 1),
            &h(&env, 0xA0),
            &0,
            &(NOW + MAX_ERASURE_SECONDS + 1)
        ),
        Err(Ok(Error::InvalidInput))
    );
}

#[test]
fn progress_after_expiry_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    env.ledger().set_timestamp(NOW + DAY + 1);
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &1),
        Err(Ok(Error::Expired))
    );
}

#[test]
fn attest_after_expiry_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    env.ledger().set_timestamp(NOW + DAY + 1);
    assert_eq!(
        c.try_attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2),
        Err(Ok(Error::Expired))
    );
}

#[test]
fn retain_after_expiry_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    env.ledger().set_timestamp(NOW + DAY + 1);
    assert_eq!(
        c.try_retain(&op, &subject, &h(&env, 1), &h(&env, 0xC0), &1),
        Err(Ok(Error::Expired))
    );
}

// ── Storage bounds and cap ─────────────────────────────────────────────────

#[test]
fn open_cap_prevents_overflow() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    for i in 0..MAX_OPEN_ERASURES as u8 {
        c.request_erasure(&subject, &h(&env, i), &h(&env, 0xA0), &(i as u64), &(NOW + DAY));
    }
    assert_eq!(c.open_erasures(&subject), MAX_OPEN_ERASURES);
    assert_eq!(
        c.try_request_erasure(
            &subject,
            &h(&env, 99),
            &h(&env, 0xA0),
            &(MAX_OPEN_ERASURES as u64),
            &(NOW + DAY)
        ),
        Err(Ok(Error::CapExceeded))
    );
}

#[test]
fn cancelling_frees_one_slot() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    for i in 0..MAX_OPEN_ERASURES as u8 {
        c.request_erasure(&subject, &h(&env, i), &h(&env, 0xA0), &(i as u64), &(NOW + DAY));
    }
    c.cancel(&subject, &h(&env, 0));
    assert_eq!(c.open_erasures(&subject), MAX_OPEN_ERASURES - 1);
    c.request_erasure(
        &subject,
        &h(&env, 99),
        &h(&env, 0xA0),
        &(MAX_OPEN_ERASURES as u64),
        &(NOW + DAY),
    );
    assert_eq!(c.open_erasures(&subject), MAX_OPEN_ERASURES);
}

#[test]
fn scope_hash_zero_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    let zero = BytesN::from_array(&env, &[0u8; 32]);
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &zero, &0, &(NOW + DAY)),
        Err(Ok(Error::InvalidInput))
    );
}

// ── Event schemas ──────────────────────────────────────────────────────────

#[test]
fn events_are_emitted_per_transition_and_silent_on_retry() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);

    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(env.events().all().len(), 1);
    // Retry: silent.
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(env.events().all().len(), 0);

    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(env.events().all().len(), 1);
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(env.events().all().len(), 0);

    c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_eq!(env.events().all().len(), 1);

    c.complete(&op, &subject, &h(&env, 1), &3);
    assert_eq!(env.events().all().len(), 1);
    // Retry complete: silent.
    c.complete(&op, &subject, &h(&env, 1), &3);
    assert_eq!(env.events().all().len(), 0);
}

// ── Version marker ─────────────────────────────────────────────────────────

#[test]
fn version_returns_one() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    assert_eq!(c.version(), 1);
}

// ── Error codes ────────────────────────────────────────────────────────────

#[test]
fn error_discriminants_stable() {
    assert_eq!(Error::NotInitialized as u32, 1);
    assert_eq!(Error::AlreadyInitialized as u32, 2);
    assert_eq!(Error::Unauthorized as u32, 3);
    assert_eq!(Error::NotFound as u32, 4);
    assert_eq!(Error::AlreadyExists as u32, 5);
    assert_eq!(Error::InvalidInput as u32, 6);
    assert_eq!(Error::InvalidState as u32, 7);
    assert_eq!(Error::InvalidTransition as u32, 8);
    assert_eq!(Error::VersionConflict as u32, 9);
    assert_eq!(Error::BadNonce as u32, 10);
    assert_eq!(Error::Expired as u32, 11);
    assert_eq!(Error::CapExceeded as u32, 12);
}

// ── Read queries ──────────────────────────────────────────────────────────

#[test]
fn get_erasure_returns_stored_record() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let rec = c.get_erasure(&subject, &h(&env, 1)).unwrap();
    assert_eq!(rec.status, ErasureStatus::Requested);
}

#[test]
fn get_erasure_missing_returns_none() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert!(c.get_erasure(&subject, &h(&env, 99)).is_none());
}

#[test]
fn get_status_tracks_current_state() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(c.get_status(&subject, &h(&env, 1)), Some(ErasureStatus::Requested));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(c.get_status(&subject, &h(&env, 1)), Some(ErasureStatus::InProgress));
    c.complete(&op, &subject, &h(&env, 1), &2);
    assert_eq!(c.get_status(&subject, &h(&env, 1)), Some(ErasureStatus::Completed));
}

// ── Audit chain ─────────────────────────────────────────────────────────

#[test]
fn audit_head_advances_at_each_step() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);

    let r = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let p = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let a = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    let d = c.complete(&op, &subject, &h(&env, 1), &3);

    assert_ne!(r.audit_head, p.audit_head);
    assert_ne!(p.audit_head, a.audit_head);
    assert_ne!(a.audit_head, d.audit_head);
}

// ── Alias coverage ────────────────────────────────────────────────────────

#[test]
fn alias_methods_work() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.init(&admin);
    c.grant_operator(&admin, &op, &true);
    let r = c.open_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r.status, ErasureStatus::Requested);
    let p = c.start(&op, &subject, &h(&env, 1), &1);
    assert_eq!(p.status, ErasureStatus::InProgress);
    let a = c.report_system(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_eq!(a.status, ErasureStatus::InProgress);
    let d = c.close(&op, &subject, &h(&env, 1), &3);
    assert_eq!(d.status, ErasureStatus::Completed);
}

// ── Concurrent conflict ────────────────────────────────────────────────────

#[test]
fn different_payload_on_same_id_conflicts() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerDataErasure, ());
    let c = CareerDataErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Different scope_hash, same erasure_id.
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xBB), &0, &(NOW + DAY)),
        Err(Ok(Error::AlreadyExists))
    );
}
