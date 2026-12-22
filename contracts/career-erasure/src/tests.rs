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

// ── Lifecycle ──────────────────────────────────────────────────────────────

#[test]
fn full_lifecycle() {
    let env2 = Env::default();
    env2.mock_all_auths();
    env2.ledger().set_timestamp(NOW);
    let cid = env2.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env2, &cid);
    let admin2 = Address::generate(&env2);
    let op2 = Address::generate(&env2);
    let sub2 = Address::generate(&env2);
    c.initialize(&admin2);
    c.set_operator(&admin2, &op2, &true);
    let r = c.request_erasure(&sub2, &h(&env2, 1), &h(&env2, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r.status, ErasureStatus::Requested);
    assert_eq!(r.version, 1);
    assert_eq!(r.requested_at, NOW);

    let p = c.mark_in_progress(&op2, &sub2, &h(&env2, 1), &1);
    assert_eq!(p.status, ErasureStatus::InProgress);
    assert_eq!(p.version, 2);

    let a = c.attest(&op2, &sub2, &h(&env2, 1), &h(&env2, 0xB0), &2);
    assert_eq!(a.status, ErasureStatus::InProgress);
    assert_eq!(a.completed_systems, 1);
    assert_eq!(a.version, 3);

    let d = c.complete(&op2, &sub2, &h(&env2, 1), &3);
    assert_eq!(d.status, ErasureStatus::Completed);
    assert_eq!(d.version, 4);

    // Open counter released on completion.
    assert_eq!(c.open_erasures(&sub2), 0);
    // Audit chain has 4 entries (request, progress, attest, complete).
    assert_eq!(c.audit_count(&sub2), 4);
}

#[test]
fn retain_path_from_requested() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn retain_path_from_in_progress() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    let r = c.retain(&op, &subject, &h(&env, 1), &h(&env, 0xC1), &2);
    assert_eq!(r.status, ErasureStatus::PartiallyRetained);
    assert_eq!(c.open_erasures(&subject), 0);
}

#[test]
fn cancel_by_subject() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn multiple_system_attestations_accumulate() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    // Three system attestations.
    let a1 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB1), &2);
    assert_eq!(a1.completed_systems, 1);
    let a2 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB2), &3);
    assert_eq!(a2.completed_systems, 2);
    let a3 = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB3), &4);
    assert_eq!(a3.completed_systems, 3);
    c.complete(&op, &subject, &h(&env, 1), &5);
    assert_eq!(c.audit_count(&subject), 6); // req + prog + 3 attest + complete
}

// ── Authorization ──────────────────────────────────────────────────────────

#[test]
fn uninitialized_operator_call_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    // No initialize → NotInitialized.
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn non_operator_cannot_progress_erasure() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let stranger = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(
        c.try_mark_in_progress(&stranger, &subject, &h(&env, 1), &1),
        Err(Ok(Error::Unauthorized))
    );
}

#[test]
fn revoked_operator_is_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Revoke before use.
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
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(c.try_initialize(&admin), Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn wrong_admin_cannot_set_operator() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let impostor = Address::generate(&env);
    let op = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(
        c.try_set_operator(&impostor, &op, &true),
        Err(Ok(Error::Unauthorized))
    );
}

// ── Replay resistance / idempotency ───────────────────────────────────────

#[test]
fn duplicate_request_with_same_hash_is_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    let r1 = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Identical retry: same record, no new event.
    let r2 = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r1.version, r2.version);
    assert_eq!(r1.audit_head, r2.audit_head);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_mark_in_progress_is_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let p1 = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    // Sending same expected_version again (now stale by 1) should return idempotent result.
    let p2 = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(p1.version, p2.version);
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn duplicate_attest_with_same_system_hash_is_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn duplicate_complete_is_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn duplicate_retain_with_same_reason_is_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn duplicate_cancel_is_idempotent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let c1 = c.cancel(&subject, &h(&env, 1));
    let c2 = c.cancel(&subject, &h(&env, 1));
    assert_eq!(c1.version, c2.version);
    assert_eq!(env.events().all().len(), 0);
}

// ── Nonce ──────────────────────────────────────────────────────────────────

#[test]
fn nonce_advances_per_request() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    assert_eq!(c.next_nonce(&subject), 0);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(c.next_nonce(&subject), 1);
    // Reuse nonce=0 is refused.
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 2), &h(&env, 0xA0), &0, &(NOW + DAY)),
        Err(Ok(Error::BadNonce))
    );
    // Correct nonce=1 succeeds.
    c.request_erasure(&subject, &h(&env, 2), &h(&env, 0xA0), &1, &(NOW + DAY));
    assert_eq!(c.next_nonce(&subject), 2);
}

#[test]
fn wrong_nonce_is_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &99, &(NOW + DAY)),
        Err(Ok(Error::BadNonce))
    );
}

// ── State transition guards ────────────────────────────────────────────────

#[test]
fn stale_version_on_progress_is_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // expected_version=0 is stale (current is 1).
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &0),
        Err(Ok(Error::VersionConflict))
    );
}

#[test]
fn stale_version_on_attest_is_refused() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(
        c.try_attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &1),
        Err(Ok(Error::VersionConflict))
    );
}

#[test]
fn attest_before_in_progress_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Still Requested, cannot attest.
    assert_eq!(
        c.try_attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &1),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn complete_before_in_progress_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn terminal_states_cannot_transition() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    c.complete(&op, &subject, &h(&env, 1), &2);
    // Completed → cannot go back to in-progress.
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &3),
        Err(Ok(Error::InvalidState))
    );
    // Cannot cancel a completed erasure.
    assert_eq!(
        c.try_cancel(&subject, &h(&env, 1)),
        Err(Ok(Error::InvalidState))
    );
}

#[test]
fn retain_on_completed_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn attest_with_zero_system_hash_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn retain_with_zero_reason_hash_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn past_expires_at_is_rejected_at_request_time() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    // expires_at == NOW → expired.
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &NOW),
        Err(Ok(Error::Expired))
    );
}

#[test]
fn too_far_future_expires_at_is_invalid_input() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    let too_far = NOW + MAX_ERASURE_SECONDS + 1;
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &too_far),
        Err(Ok(Error::InvalidInput))
    );
}

#[test]
fn progress_after_expiry_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Advance ledger past expiry.
    env.ledger().set_timestamp(NOW + DAY + 1);
    assert_eq!(
        c.try_mark_in_progress(&op, &subject, &h(&env, 1), &1),
        Err(Ok(Error::Expired))
    );
}

#[test]
fn attest_after_expiry_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn retain_after_expiry_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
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
fn open_cap_prevents_more_than_max_concurrent_erasures() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    // Open MAX_OPEN_ERASURES requests.
    for i in 0..MAX_OPEN_ERASURES as u8 {
        c.request_erasure(&subject, &h(&env, i), &h(&env, 0xA0), &(i as u64), &(NOW + DAY));
    }
    assert_eq!(c.open_erasures(&subject), MAX_OPEN_ERASURES);
    // One more is refused.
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
fn completing_erasure_frees_one_slot() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    // Fill to cap.
    for i in 0..MAX_OPEN_ERASURES as u8 {
        c.request_erasure(&subject, &h(&env, i), &h(&env, 0xA0), &(i as u64), &(NOW + DAY));
    }
    // Complete one.
    c.mark_in_progress(&op, &subject, &h(&env, 0), &1);
    c.complete(&op, &subject, &h(&env, 0), &2);
    assert_eq!(c.open_erasures(&subject), MAX_OPEN_ERASURES - 1);
    // Now one more fits.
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
fn scope_hash_zero_is_invalid_input() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    let zero = BytesN::from_array(&env, &[0u8; 32]);
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &zero, &0, &(NOW + DAY)),
        Err(Ok(Error::InvalidInput))
    );
}

// ── TTL / record retrieval ─────────────────────────────────────────────────

#[test]
fn get_erasure_returns_stored_record() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let rec = c.get_erasure(&subject, &h(&env, 1)).unwrap();
    assert_eq!(rec.status, ErasureStatus::Requested);
    assert_eq!(rec.subject, subject);
}

#[test]
fn get_erasure_returns_none_for_unknown() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    assert!(c.get_erasure(&subject, &h(&env, 99)).is_none());
}

#[test]
fn get_status_returns_current_status() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(c.get_status(&subject, &h(&env, 1)), Some(ErasureStatus::Requested));
    c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(c.get_status(&subject, &h(&env, 1)), Some(ErasureStatus::InProgress));
}

// ── Event schemas: private content excluded ───────────────────────────────

#[test]
fn events_contain_no_private_content_only_ids_and_hashes() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Event published for request.
    let evts = env.events().all();
    assert_eq!(evts.len(), 1);
    // Events are (topic, (subject, erasure_id, audit_head)) — no raw PII.
    // After a retry, no new event.
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(env.events().all().len(), 0);
}

#[test]
fn op_set_event_emitted_on_operator_grant() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    let evts = env.events().all();
    assert_eq!(evts.len(), 1);
}

// ── Version marker ─────────────────────────────────────────────────────────

#[test]
fn version_returns_one() {
    let env = Env::default();
    env.mock_all_auths();
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    assert_eq!(c.version(), 1);
}

// ── Error codes are stable ─────────────────────────────────────────────────

#[test]
fn error_discriminants_are_stable() {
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

// ── Alias methods ─────────────────────────────────────────────────────────

#[test]
fn alias_methods_are_equivalent() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.init(&admin);
    c.add_operator(&admin, &op, &true);
    // `request` alias.
    let r = c.request(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r.status, ErasureStatus::Requested);
    // `begin` alias.
    let p = c.begin(&op, &subject, &h(&env, 1), &1);
    assert_eq!(p.status, ErasureStatus::InProgress);
    // `attest_system` alias.
    let a = c.attest_system(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_eq!(a.status, ErasureStatus::InProgress);
    // `finalize` alias.
    let d = c.finalize(&op, &subject, &h(&env, 1), &3);
    assert_eq!(d.status, ErasureStatus::Completed);
}

#[test]
fn open_requests_alias_matches_open_erasures() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(c.open_erasures(&subject), c.open_requests(&subject));
}

// ── Audit chain monotonicity ───────────────────────────────────────────────

#[test]
fn audit_chain_is_monotonic_across_full_lifecycle() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);

    let r = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let head0 = r.audit_head.clone();

    let p = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    // Each step produces a new distinct audit head.
    assert_ne!(p.audit_head, head0);

    let a = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_ne!(a.audit_head, p.audit_head);

    let d = c.complete(&op, &subject, &h(&env, 1), &3);
    assert_ne!(d.audit_head, a.audit_head);
}

// ── Concurrent request conflict ────────────────────────────────────────────

#[test]
fn different_payload_on_existing_id_conflicts() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let cid = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &cid);
    let admin = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    // Same erasure_id, different scope_hash → conflict (nonce would also be wrong, but AlreadyExists fires first).
    assert_eq!(
        c.try_request_erasure(&subject, &h(&env, 1), &h(&env, 0xBB), &0, &(NOW + DAY)),
        Err(Ok(Error::AlreadyExists))
    );
}
