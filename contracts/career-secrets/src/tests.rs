use super::*;
use soroban_sdk::{testutils::Address as _, Address, BytesN, Env};

// ── Test fixtures ────────────────────────────────────────────────────────────

struct Ctx<'a> {
    env: Env,
    client: CareerSecretsClient<'a>,
    admin: Address,
    op: Address,
    tenant: BytesN<32>,
}

fn b32(env: &Env, v: u8) -> BytesN<32> {
    BytesN::from_array(env, &[v; 32])
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(CareerSecrets, ());
    let client = CareerSecretsClient::new(&env, &id);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let tenant = b32(&env, 0xAA);
    client.initialize(&admin);
    client.set_operator(&admin, &tenant, &op, &true);
    Ctx { env, client, admin, op, tenant }
}

fn register_one(ctx: &Ctx, field_id: BytesN<32>, nonce: u64) -> SecretCommitment {
    ctx.client.register(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &FieldClass::ProviderToken,
        &b32(&ctx.env, 0x01),
        &b32(&ctx.env, 0xEE),
        &nonce,
    )
}

// ── Initialization ───────────────────────────────────────────────────────────

#[test]
fn initialize_sets_schema_version() {
    let ctx = setup();
    assert_eq!(ctx.client.schema_version(), SCHEMA_VERSION);
}

#[test]
fn initialize_twice_rejected() {
    let ctx = setup();
    let err = ctx.client.try_initialize(&ctx.admin).unwrap_err().unwrap();
    assert_eq!(err, Error::AlreadyInitialized);
}

// ── Operator management ──────────────────────────────────────────────────────

#[test]
fn set_operator_requires_admin() {
    let ctx = setup();
    let stranger = Address::generate(&ctx.env);
    let err = ctx
        .client
        .try_set_operator(&stranger, &ctx.tenant, &stranger, &true)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::Unauthorized);
}

#[test]
fn revoked_operator_cannot_register() {
    let ctx = setup();
    ctx.client.set_operator(&ctx.admin, &ctx.tenant, &ctx.op, &false);
    let err = ctx
        .client
        .try_register(
            &ctx.op,
            &ctx.tenant,
            &b32(&ctx.env, 1),
            &FieldClass::ContactDetail,
            &b32(&ctx.env, 2),
            &b32(&ctx.env, 3),
            &0,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::Unauthorized);
    // Nonce must not have advanced.
    assert_eq!(ctx.client.next_nonce(&ctx.op), 0);
}

#[test]
fn tenant_isolation_deny_by_default() {
    let ctx = setup();
    let other_tenant = b32(&ctx.env, 0xBB);
    // op holds a grant only for ctx.tenant, not other_tenant
    let err = ctx
        .client
        .try_register(
            &ctx.op,
            &other_tenant,
            &b32(&ctx.env, 1),
            &FieldClass::IdentityReference,
            &b32(&ctx.env, 2),
            &b32(&ctx.env, 3),
            &0,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::Unauthorized);
}

#[test]
fn is_operator_reflects_grant_state() {
    let ctx = setup();
    assert!(ctx.client.is_operator(&ctx.tenant, &ctx.op));
    let other = Address::generate(&ctx.env);
    assert!(!ctx.client.is_operator(&ctx.tenant, &other));
    ctx.client.set_operator(&ctx.admin, &ctx.tenant, &ctx.op, &false);
    assert!(!ctx.client.is_operator(&ctx.tenant, &ctx.op));
}

// ── Register ─────────────────────────────────────────────────────────────────

#[test]
fn register_stores_commitment_and_audit() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 0x10);
    let commitment = b32(&ctx.env, 0x01);
    let reason = b32(&ctx.env, 0xEE);
    let rec = ctx.client.register(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &FieldClass::ProviderToken,
        &commitment,
        &reason,
        &0,
    );
    assert_eq!(rec.state, CommitmentState::Active);
    assert_eq!(rec.version, 1);
    assert_eq!(rec.commitment, commitment);
    assert_eq!(rec.field_class, FieldClass::ProviderToken);
    assert_eq!(rec.tenant_id, ctx.tenant);

    // Audit entry for version 1 is recorded.
    let audit = ctx
        .client
        .get_audit(&ctx.tenant, &field_id, &1)
        .unwrap();
    assert_eq!(audit.state, CommitmentState::Active);
    assert_eq!(audit.version, 1);
    assert_eq!(audit.reason_hash, reason);
    assert_eq!(audit.actor, ctx.op);

    // Counts updated.
    assert_eq!(ctx.client.total_count(), 1);
    assert_eq!(ctx.client.class_count(&ctx.tenant, &FieldClass::ProviderToken), 1);
    assert_eq!(ctx.client.next_nonce(&ctx.op), 1);
}

#[test]
fn register_all_field_classes() {
    let ctx = setup();
    let classes = [
        FieldClass::ProviderToken,
        FieldClass::ContactDetail,
        FieldClass::AccommodationData,
        FieldClass::IdentityReference,
        FieldClass::PrivateNote,
        FieldClass::EvidenceKey,
        FieldClass::PayoutReference,
    ];
    for (i, class) in classes.iter().enumerate() {
        let field_id = b32(&ctx.env, i as u8 + 1);
        let rec = ctx.client.register(
            &ctx.op,
            &ctx.tenant,
            &field_id,
            class,
            &b32(&ctx.env, i as u8 + 0x10),
            &b32(&ctx.env, 0xEE),
            &(i as u64),
        );
        assert_eq!(rec.state, CommitmentState::Active);
        assert_eq!(rec.field_class, *class);
    }
    assert_eq!(ctx.client.total_count(), 7);
}

#[test]
fn register_duplicate_field_id_rejected() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);
    let err = ctx
        .client
        .try_register(
            &ctx.op,
            &ctx.tenant,
            &field_id,
            &FieldClass::ProviderToken,
            &b32(&ctx.env, 2),
            &b32(&ctx.env, 0xEE),
            &1,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::AlreadyExists);
    // Soroban atomically reverts all storage writes on a failed call, including
    // the nonce advance. Only the first (successful) registration advanced the
    // nonce, so next_nonce is 1.
    assert_eq!(ctx.client.next_nonce(&ctx.op), 1);
}

#[test]
fn zero_commitment_rejected_on_register() {
    let ctx = setup();
    let err = ctx
        .client
        .try_register(
            &ctx.op,
            &ctx.tenant,
            &b32(&ctx.env, 1),
            &FieldClass::EvidenceKey,
            &b32(&ctx.env, 0), // zero hash
            &b32(&ctx.env, 0xEE),
            &0,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::ZeroCommitment);
    // Nonce must not have advanced on validation failure.
    assert_eq!(ctx.client.next_nonce(&ctx.op), 0);
}

// ── Rotate ───────────────────────────────────────────────────────────────────

#[test]
fn rotate_advances_version_and_records_audit() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);

    let new_comm = b32(&ctx.env, 0x42);
    let reason = b32(&ctx.env, 0xAB);
    let rec = ctx.client.rotate(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &new_comm,
        &reason,
        &1, // expected_version
        &1, // nonce
    );
    assert_eq!(rec.state, CommitmentState::Active);
    assert_eq!(rec.version, 2);
    assert_eq!(rec.commitment, new_comm);

    let audit = ctx.client.get_audit(&ctx.tenant, &field_id, &2).unwrap();
    assert_eq!(audit.state, CommitmentState::Rotated);
    assert_eq!(audit.version, 2);
    assert_eq!(audit.reason_hash, reason);

    // Verify works with new commitment.
    assert!(ctx.client.verify(&ctx.tenant, &field_id, &new_comm));
    // Old commitment no longer verifies.
    assert!(!ctx.client.verify(&ctx.tenant, &field_id, &b32(&ctx.env, 0x01)));
}

#[test]
fn rotate_requires_active_state() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);
    // Void the record.
    ctx.client.void(&ctx.op, &ctx.tenant, &field_id, &b32(&ctx.env, 0xFF), &1, &1);
    // Now rotate must fail.
    let err = ctx
        .client
        .try_rotate(
            &ctx.op,
            &ctx.tenant,
            &field_id,
            &b32(&ctx.env, 0x55),
            &b32(&ctx.env, 0xFF),
            &2,
            &2,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::InvalidState);
}

#[test]
fn rotate_version_conflict_rejected() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);
    // Wrong expected_version (0 instead of 1).
    let err = ctx
        .client
        .try_rotate(
            &ctx.op,
            &ctx.tenant,
            &field_id,
            &b32(&ctx.env, 0x55),
            &b32(&ctx.env, 0xFF),
            &0, // wrong version
            &1,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::VersionConflict);
}

#[test]
fn rotate_same_commitment_rejected() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    let comm = b32(&ctx.env, 0x01);
    register_one(&ctx, field_id.clone(), 0);
    let err = ctx
        .client
        .try_rotate(
            &ctx.op,
            &ctx.tenant,
            &field_id,
            &comm, // same as registered
            &b32(&ctx.env, 0xFF),
            &1,
            &1,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::InvalidInput);
}

// ── Void ─────────────────────────────────────────────────────────────────────

#[test]
fn void_clears_commitment_and_is_terminal() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);

    let rec = ctx.client.void(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &b32(&ctx.env, 0xDE),
        &1,
        &1,
    );
    assert_eq!(rec.state, CommitmentState::Voided);
    // Commitment is zeroed out.
    assert_eq!(rec.commitment, b32(&ctx.env, 0));

    // verify returns false for a voided record.
    assert!(!ctx.client.verify(&ctx.tenant, &field_id, &b32(&ctx.env, 0x01)));

    // Second void attempt is rejected.
    let err = ctx
        .client
        .try_void(&ctx.op, &ctx.tenant, &field_id, &b32(&ctx.env, 0xFF), &2, &2)
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::InvalidState);
}

#[test]
fn void_version_conflict_rejected() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);
    let err = ctx
        .client
        .try_void(
            &ctx.op,
            &ctx.tenant,
            &field_id,
            &b32(&ctx.env, 0xDE),
            &0, // wrong version
            &1,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::VersionConflict);
}

// ── Replay resistance (nonce) ─────────────────────────────────────────────────

#[test]
fn replayed_nonce_rejected() {
    let ctx = setup();
    let f1 = b32(&ctx.env, 1);
    let f2 = b32(&ctx.env, 2);
    register_one(&ctx, f1.clone(), 0);
    // Reuse nonce 0 — must fail.
    let err = ctx
        .client
        .try_register(
            &ctx.op,
            &ctx.tenant,
            &f2,
            &FieldClass::ContactDetail,
            &b32(&ctx.env, 0x55),
            &b32(&ctx.env, 0xEE),
            &0,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::BadNonce);
    assert_eq!(ctx.client.next_nonce(&ctx.op), 1);
}

#[test]
fn skipped_nonce_rejected() {
    let ctx = setup();
    let f1 = b32(&ctx.env, 1);
    // Nonce 0 is expected; supply 5.
    let err = ctx
        .client
        .try_register(
            &ctx.op,
            &ctx.tenant,
            &f1,
            &FieldClass::PayoutReference,
            &b32(&ctx.env, 0x01),
            &b32(&ctx.env, 0xEE),
            &5,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::BadNonce);
    // Nonce must not advance.
    assert_eq!(ctx.client.next_nonce(&ctx.op), 0);
}

#[test]
fn failed_validation_does_not_advance_nonce() {
    // ZeroCommitment is checked before nonce, so nonce stays at 0.
    let ctx = setup();
    let _ = ctx.client.try_register(
        &ctx.op,
        &ctx.tenant,
        &b32(&ctx.env, 1),
        &FieldClass::EvidenceKey,
        &b32(&ctx.env, 0), // zero commitment
        &b32(&ctx.env, 0xEE),
        &0,
    );
    assert_eq!(ctx.client.next_nonce(&ctx.op), 0);
}

// ── Concurrent / idempotent protection ──────────────────────────────────────

#[test]
fn concurrent_register_same_field_first_writer_wins() {
    // Both operators attempt to register the same field_id.
    let ctx = setup();
    let op2 = Address::generate(&ctx.env);
    ctx.client.set_operator(&ctx.admin, &ctx.tenant, &op2, &true);
    let field_id = b32(&ctx.env, 0x20);
    // op succeeds with nonce 0.
    ctx.client.register(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &FieldClass::PrivateNote,
        &b32(&ctx.env, 0x01),
        &b32(&ctx.env, 0xEE),
        &0,
    );
    // op2 uses its own nonce 0 but the field_id is already taken.
    let err = ctx
        .client
        .try_register(
            &op2,
            &ctx.tenant,
            &field_id,
            &FieldClass::PrivateNote,
            &b32(&ctx.env, 0x02),
            &b32(&ctx.env, 0xEE),
            &0,
        )
        .unwrap_err()
        .unwrap();
    assert_eq!(err, Error::AlreadyExists);
}

// ── Verify ───────────────────────────────────────────────────────────────────

#[test]
fn verify_returns_false_for_unknown_field() {
    let ctx = setup();
    assert!(!ctx.client.verify(&ctx.tenant, &b32(&ctx.env, 0xFF), &b32(&ctx.env, 0x01)));
}

#[test]
fn verify_matches_active_commitment_only() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    let comm = b32(&ctx.env, 0x01);
    register_one(&ctx, field_id.clone(), 0);
    assert!(ctx.client.verify(&ctx.tenant, &field_id, &comm));
    // Wrong commitment.
    assert!(!ctx.client.verify(&ctx.tenant, &field_id, &b32(&ctx.env, 0x02)));
}

// ── get_commitment / get_audit ───────────────────────────────────────────────

#[test]
fn get_commitment_returns_none_for_unknown() {
    let ctx = setup();
    assert!(ctx
        .client
        .get_commitment(&ctx.tenant, &b32(&ctx.env, 0xFF))
        .is_none());
}

#[test]
fn get_audit_missing_version_returns_none() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 1);
    register_one(&ctx, field_id.clone(), 0);
    assert!(ctx.client.get_audit(&ctx.tenant, &field_id, &0).is_none());
    assert!(ctx.client.get_audit(&ctx.tenant, &field_id, &99).is_none());
}

// ── Storage bounds ───────────────────────────────────────────────────────────

#[test]
fn class_count_per_tenant_tracked_correctly() {
    let ctx = setup();
    for i in 0u8..5 {
        ctx.client.register(
            &ctx.op,
            &ctx.tenant,
            &b32(&ctx.env, i + 1),
            &FieldClass::IdentityReference,
            &b32(&ctx.env, i + 0x10),
            &b32(&ctx.env, 0xEE),
            &(i as u64),
        );
    }
    assert_eq!(
        ctx.client.class_count(&ctx.tenant, &FieldClass::IdentityReference),
        5
    );
    assert_eq!(
        ctx.client.class_count(&ctx.tenant, &FieldClass::ContactDetail),
        0
    );
}

// ── Full lifecycle: register → rotate → void ─────────────────────────────────

#[test]
fn full_lifecycle() {
    let ctx = setup();
    let field_id = b32(&ctx.env, 0x50);

    // 1. Register.
    let r1 = register_one(&ctx, field_id.clone(), 0);
    assert_eq!(r1.state, CommitmentState::Active);
    assert_eq!(r1.version, 1);

    // 2. Rotate.
    let new_comm = b32(&ctx.env, 0xAA);
    let r2 = ctx.client.rotate(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &new_comm,
        &b32(&ctx.env, 0xBB),
        &1,
        &1,
    );
    assert_eq!(r2.state, CommitmentState::Active);
    assert_eq!(r2.version, 2);

    // 3. Rotate again.
    let r3 = ctx.client.rotate(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &b32(&ctx.env, 0xCC),
        &b32(&ctx.env, 0xDD),
        &2,
        &2,
    );
    assert_eq!(r3.version, 3);

    // 4. Void.
    let r4 = ctx.client.void(
        &ctx.op,
        &ctx.tenant,
        &field_id,
        &b32(&ctx.env, 0xFF),
        &3,
        &3,
    );
    assert_eq!(r4.state, CommitmentState::Voided);
    assert_eq!(r4.version, 4);

    // All audit entries present.
    for v in 1u32..=4 {
        assert!(ctx.client.get_audit(&ctx.tenant, &field_id, &v).is_some());
    }
    // After void, verify always false.
    assert!(!ctx.client.verify(&ctx.tenant, &field_id, &b32(&ctx.env, 0xCC)));
}

// ── Error codes complete (error schema stability) ────────────────────────────

#[test]
fn error_discriminants_are_stable() {
    assert_eq!(Error::NotInitialized as u32, 1);
    assert_eq!(Error::AlreadyInitialized as u32, 2);
    assert_eq!(Error::Unauthorized as u32, 3);
    assert_eq!(Error::NotFound as u32, 4);
    assert_eq!(Error::AlreadyExists as u32, 5);
    assert_eq!(Error::InvalidInput as u32, 6);
    assert_eq!(Error::InvalidState as u32, 7);
    assert_eq!(Error::VersionConflict as u32, 8);
    assert_eq!(Error::BadNonce as u32, 9);
    assert_eq!(Error::CapExceeded as u32, 10);
    assert_eq!(Error::Overflow as u32, 11);
    assert_eq!(Error::ZeroCommitment as u32, 12);
    assert_eq!(Error::TenantMismatch as u32, 13);
}

// ── Field class discriminants stable (event schema stability) ────────────────

#[test]
fn field_class_discriminants_are_stable() {
    assert_eq!(FieldClass::ProviderToken as u32, 1);
    assert_eq!(FieldClass::ContactDetail as u32, 2);
    assert_eq!(FieldClass::AccommodationData as u32, 3);
    assert_eq!(FieldClass::IdentityReference as u32, 4);
    assert_eq!(FieldClass::PrivateNote as u32, 5);
    assert_eq!(FieldClass::EvidenceKey as u32, 6);
    assert_eq!(FieldClass::PayoutReference as u32, 7);
}

// ── State discriminants stable ────────────────────────────────────────────────

#[test]
fn commitment_state_discriminants_are_stable() {
    assert_eq!(CommitmentState::Active as u32, 1);
    assert_eq!(CommitmentState::Rotated as u32, 2);
    assert_eq!(CommitmentState::Voided as u32, 3);
}
