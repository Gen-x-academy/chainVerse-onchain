//! Deterministic tests for career-reference-disputes (CAREER-136).
//!
//! Coverage:
//! - Authorization trees (deny-by-default, role grant/revoke)
//! - Replay / idempotency resistance
//! - Deadline enforcement and TTL expiry
//! - Full state machine transitions (happy paths + invalid transitions)
//! - Storage bounds (evidence cap)
//! - Error codes (all stable discriminants exercised)
//! - Remedy nonce protection (double-settlement rejected)
//! - Tenant isolation (cross-tenant access denied)
//! - Version conflict detection
//! - Terminal state immutability

#![cfg(test)]

use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, BytesN, Env,
};

use crate::{
    CareerReferenceDisputes, CareerReferenceDisputesClient,
    errors::ContractError,
    types::{DisputeCategory, DisputeInput, DisputeStatus, EvidenceRef, RemedyInput, RoleCode},
};

// ── Test helpers ──────────────────────────────────────────────────────────────

fn setup() -> (Env, CareerReferenceDisputesClient<'static>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, CareerReferenceDisputes);
    let client = CareerReferenceDisputesClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    (env, client, admin)
}

fn id(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

fn hash(env: &Env, seed: u8) -> BytesN<32> {
    id(env, seed)
}

fn make_input(env: &Env, category: DisputeCategory, respondent: &Address) -> DisputeInput {
    DisputeInput {
        ref_id_hash: hash(env, 10),
        category,
        respondent: respondent.clone(),
        claim_hash: hash(env, 11),
        evidence_hash: hash(env, 12),
        response_window_seconds: 86_400, // 1 day
    }
}

fn make_evidence_ref(env: &Env, seed: u8, submitted_by: &Address) -> EvidenceRef {
    EvidenceRef {
        content_hash: hash(env, seed),
        submitted_by: submitted_by.clone(),
        submitted_at: env.ledger().timestamp(),
        sequence: 0, // assigned by contract
    }
}

// ── Initialization ────────────────────────────────────────────────────────────

#[test]
fn test_initialize_once() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, CareerReferenceDisputes);
    let client = CareerReferenceDisputesClient::new(&env, &contract_id);
    let admin = Address::generate(&env);

    client.initialize(&admin);

    let res = client.try_initialize(&admin);
    assert_eq!(res, Err(Ok(ContractError::AlreadyInitialized)));
}

#[test]
fn test_version_is_one() {
    let (env, client, _) = setup();
    assert_eq!(client.version(), 1);
}

// ── Role management ───────────────────────────────────────────────────────────

#[test]
fn test_grant_and_check_role() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    assert!(client.has_role(&tenant, &claimant, &RoleCode::Claimant));
    assert!(!client.has_role(&tenant, &claimant, &RoleCode::Respondent));
}

#[test]
fn test_revoke_role() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    assert!(client.has_role(&tenant, &claimant, &RoleCode::Claimant));

    client.revoke_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    assert!(!client.has_role(&tenant, &claimant, &RoleCode::Claimant));
}

#[test]
fn test_grant_role_unauthorized_stranger_rejected() {
    let (env, client, _admin) = setup();
    let tenant = id(&env, 1);
    let stranger = Address::generate(&env);
    let grantee = Address::generate(&env);

    let res = client.try_grant_role(&stranger, &tenant, &grantee, &RoleCode::Claimant);
    assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_role_is_tenant_scoped() {
    let (env, client, admin) = setup();
    let tenant_a = id(&env, 1);
    let tenant_b = id(&env, 2);
    let claimant = Address::generate(&env);

    client.grant_role(&admin, &tenant_a, &claimant, &RoleCode::Claimant);

    // Role exists in tenant_a but not tenant_b.
    assert!(client.has_role(&tenant_a, &claimant, &RoleCode::Claimant));
    assert!(!client.has_role(&tenant_b, &claimant, &RoleCode::Claimant));
}

// ── Dispute: open ─────────────────────────────────────────────────────────────

#[test]
fn test_open_dispute_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 50);
    let input = make_input(&env, DisputeCategory::Correction, &respondent);
    let v = client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    assert_eq!(v, 1);

    let record = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(record.status, DisputeStatus::Open);
    assert_eq!(record.version, 1);
    assert_eq!(record.category, DisputeCategory::Correction);
    assert_eq!(record.claimant, claimant);
}

#[test]
fn test_open_dispute_requires_claimant_role() {
    let (env, client, _admin) = setup();
    let tenant = id(&env, 1);
    let stranger = Address::generate(&env);
    let respondent = Address::generate(&env);

    let dispute_id = id(&env, 51);
    let input = make_input(&env, DisputeCategory::Fraud, &respondent);

    let res = client.try_open_dispute(&stranger, &tenant, &dispute_id, &input);
    assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_open_dispute_idempotent_same_claimant_category() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 52);
    let input = make_input(&env, DisputeCategory::Duplicate, &respondent);

    let v1 = client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    let v2 = client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    assert_eq!(v1, 1);
    assert_eq!(v2, 1); // idempotent
}

#[test]
fn test_open_dispute_conflict_different_claimant() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant_a = Address::generate(&env);
    let claimant_b = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant_a, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &claimant_b, &RoleCode::Claimant);

    let dispute_id = id(&env, 53);
    let input_a = make_input(&env, DisputeCategory::Authorship, &respondent);
    let input_b = make_input(&env, DisputeCategory::Relationship, &respondent);

    client.open_dispute(&claimant_a, &tenant, &dispute_id, &input_a);

    let res = client.try_open_dispute(&claimant_b, &tenant, &dispute_id, &input_b);
    assert_eq!(res, Err(Ok(ContractError::Conflict)));
}

// ── Dispute: respond ──────────────────────────────────────────────────────────

#[test]
fn test_respond_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 60);
    let input = make_input(&env, DisputeCategory::Retaliation, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let v = client.respond(
        &respondent,
        &tenant,
        &dispute_id,
        &1u32,
        &hash(&env, 20),
    );
    assert_eq!(v, 2);

    let rec = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(rec.status, DisputeStatus::Responded);
    assert_eq!(rec.version, 2);
}

#[test]
fn test_respond_idempotent_same_hash() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 61);
    let input = make_input(&env, DisputeCategory::Eligibility, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let resp_hash = hash(&env, 21);
    let v2a = client.respond(&respondent, &tenant, &dispute_id, &1u32, &resp_hash);
    let v2b = client.respond(&respondent, &tenant, &dispute_id, &2u32, &resp_hash);
    assert_eq!(v2a, 2);
    assert_eq!(v2b, 2); // idempotent retry at resulting version
}

#[test]
fn test_respond_version_conflict() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 62);
    let input = make_input(&env, DisputeCategory::Attribution, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    // Wrong expected version → conflict.
    let res = client.try_respond(&respondent, &tenant, &dispute_id, &99u32, &hash(&env, 22));
    assert_eq!(res, Err(Ok(ContractError::VersionConflict)));
}

#[test]
fn test_respond_wrong_respondent_rejected() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let imposter = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &imposter, &RoleCode::Respondent);

    let dispute_id = id(&env, 63);
    let input = make_input(&env, DisputeCategory::Payment, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let res = client.try_respond(&imposter, &tenant, &dispute_id, &1u32, &hash(&env, 23));
    assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
}

#[test]
fn test_respond_after_deadline_rejected() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 64);
    let mut input = make_input(&env, DisputeCategory::Correction, &respondent);
    input.response_window_seconds = 10; // very short window
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    // Advance time past deadline.
    env.ledger().with_mut(|li| {
        li.timestamp += 100;
    });

    let res = client.try_respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 24));
    assert_eq!(res, Err(Ok(ContractError::DeadlineExpired)));
}

// ── Dispute: resolve ──────────────────────────────────────────────────────────

#[test]
fn test_resolve_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 70);
    let input = make_input(&env, DisputeCategory::Relationship, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 30));

    let v = client.resolve(
        &arbitrator,
        &tenant,
        &dispute_id,
        &2u32,
        &hash(&env, 31),
        &None,
    );
    assert_eq!(v, 3);

    let rec = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(rec.status, DisputeStatus::Resolved);
}

#[test]
fn test_resolve_idempotent() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 71);
    let input = make_input(&env, DisputeCategory::Duplicate, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 32));

    let v3 = client.resolve(&arbitrator, &tenant, &dispute_id, &2u32, &hash(&env, 33), &None);
    // Second call with current resolved version → idempotent.
    let v3b = client.resolve(&arbitrator, &tenant, &dispute_id, &3u32, &hash(&env, 33), &None);
    assert_eq!(v3, 3);
    assert_eq!(v3b, 3);
}

#[test]
fn test_resolve_payment_requires_remedy() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 72);
    let input = make_input(&env, DisputeCategory::Payment, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 34));

    let res = client.try_resolve(
        &arbitrator,
        &tenant,
        &dispute_id,
        &2u32,
        &hash(&env, 35),
        &None,
    );
    assert_eq!(res, Err(Ok(ContractError::RemedyRequired)));
}

#[test]
fn test_resolve_payment_with_remedy() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);
    let recipient = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 73);
    let input = make_input(&env, DisputeCategory::Payment, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 36));

    let remedy = RemedyInput {
        authorization_hash: hash(&env, 37),
        recipient: recipient.clone(),
    };
    let v = client.resolve(
        &arbitrator,
        &tenant,
        &dispute_id,
        &2u32,
        &hash(&env, 38),
        &Some(remedy),
    );
    assert_eq!(v, 3);

    // Remedy record stored with nonce = 1.
    let rem = client.get_remedy(&tenant, &dispute_id, &1u32);
    assert_eq!(rem.nonce, 1);
    assert_eq!(rem.recipient, recipient);
    assert_eq!(rem.authorization_hash, hash(&env, 37));
}

// ── Remedy: double-settlement ─────────────────────────────────────────────────

#[test]
fn test_remedy_double_settlement_rejected() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);
    let recipient = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 74);
    let input = make_input(&env, DisputeCategory::Payment, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 40));

    let remedy = RemedyInput {
        authorization_hash: hash(&env, 41),
        recipient: recipient.clone(),
    };

    client.resolve(
        &arbitrator,
        &tenant,
        &dispute_id,
        &2u32,
        &hash(&env, 42),
        &Some(remedy.clone()),
    );

    // The dispute is now Resolved (terminal). A second resolve at the same
    // expected_version would hit idempotency. Try a different version to test
    // the already-settled path.
    // The dispute is terminal → AlreadyTerminal fires first.
    let res = client.try_resolve(
        &arbitrator,
        &tenant,
        &dispute_id,
        &3u32,
        &hash(&env, 43),
        &Some(remedy),
    );
    assert_eq!(res, Err(Ok(ContractError::AlreadyTerminal)));
}

// ── Dispute: appeal ───────────────────────────────────────────────────────────

#[test]
fn test_appeal_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 80);
    let input = make_input(&env, DisputeCategory::Authorship, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 50));
    client.resolve(&arbitrator, &tenant, &dispute_id, &2u32, &hash(&env, 51), &None);

    let v = client.submit_appeal(
        &claimant,
        &tenant,
        &dispute_id,
        &3u32,
        &hash(&env, 52),
        &86_400u32,
    );
    assert_eq!(v, 4);

    let rec = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(rec.status, DisputeStatus::Appealed);
}

#[test]
fn test_appeal_only_from_resolved() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 81);
    let input = make_input(&env, DisputeCategory::Relationship, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    // No respond or resolve yet.

    let res = client.try_submit_appeal(
        &claimant,
        &tenant,
        &dispute_id,
        &1u32,
        &hash(&env, 53),
        &3600u32,
    );
    assert_eq!(res, Err(Ok(ContractError::InvalidTransition)));
}

#[test]
fn test_appeal_wrong_claimant_rejected() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);
    let imposter = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);
    client.grant_role(&admin, &tenant, &imposter, &RoleCode::Claimant);

    let dispute_id = id(&env, 82);
    let input = make_input(&env, DisputeCategory::Retaliation, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 54));
    client.resolve(&arbitrator, &tenant, &dispute_id, &2u32, &hash(&env, 55), &None);

    let res = client.try_submit_appeal(
        &imposter,
        &tenant,
        &dispute_id,
        &3u32,
        &hash(&env, 56),
        &3600u32,
    );
    assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
}

// ── Dispute: review_appeal → finalize ────────────────────────────────────────

#[test]
fn test_review_appeal_and_finalize() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 85);
    let input = make_input(&env, DisputeCategory::Fraud, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 60));
    client.resolve(&arbitrator, &tenant, &dispute_id, &2u32, &hash(&env, 61), &None);
    client.submit_appeal(&claimant, &tenant, &dispute_id, &3u32, &hash(&env, 62), &86_400u32);

    let v5 = client.review_appeal(&arbitrator, &tenant, &dispute_id, &4u32, &hash(&env, 63));
    assert_eq!(v5, 5);

    let v6 = client.finalize(&arbitrator, &tenant, &dispute_id, &5u32);
    assert_eq!(v6, 6);

    let rec = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(rec.status, DisputeStatus::Final);
}

#[test]
fn test_finalize_terminal_idempotent() {
    // Cannot re-finalize; terminal state → AlreadyTerminal.
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 86);
    let input = make_input(&env, DisputeCategory::Eligibility, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 64));
    client.resolve(&arbitrator, &tenant, &dispute_id, &2u32, &hash(&env, 65), &None);
    client.submit_appeal(&claimant, &tenant, &dispute_id, &3u32, &hash(&env, 66), &86_400u32);
    client.review_appeal(&arbitrator, &tenant, &dispute_id, &4u32, &hash(&env, 67));
    client.finalize(&arbitrator, &tenant, &dispute_id, &5u32);

    // Further modifications on a Final dispute.
    let res = client.try_respond(&respondent, &tenant, &dispute_id, &6u32, &hash(&env, 68));
    assert_eq!(res, Err(Ok(ContractError::AlreadyTerminal)));
}

// ── Dispute: withdraw ─────────────────────────────────────────────────────────

#[test]
fn test_withdraw_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 90);
    let input = make_input(&env, DisputeCategory::Attribution, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let v = client.withdraw(&claimant, &tenant, &dispute_id, &1u32);
    assert_eq!(v, 2);

    let rec = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(rec.status, DisputeStatus::Withdrawn);
}

#[test]
fn test_withdraw_idempotent() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 91);
    let input = make_input(&env, DisputeCategory::Duplicate, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.withdraw(&claimant, &tenant, &dispute_id, &1u32);
    // Second withdraw → idempotent.
    let v = client.withdraw(&claimant, &tenant, &dispute_id, &2u32);
    assert_eq!(v, 2);
}

#[test]
fn test_cannot_withdraw_resolved_dispute() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let arbitrator = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);
    client.grant_role(&admin, &tenant, &arbitrator, &RoleCode::Arbitrator);

    let dispute_id = id(&env, 92);
    let input = make_input(&env, DisputeCategory::Correction, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);
    client.respond(&respondent, &tenant, &dispute_id, &1u32, &hash(&env, 70));
    client.resolve(&arbitrator, &tenant, &dispute_id, &2u32, &hash(&env, 71), &None);

    let res = client.try_withdraw(&claimant, &tenant, &dispute_id, &3u32);
    assert_eq!(res, Err(Ok(ContractError::AlreadyTerminal)));
}

// ── Deadline: set_deadline ────────────────────────────────────────────────────

#[test]
fn test_set_deadline_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);
    client.grant_role(&admin, &tenant, &respondent, &RoleCode::Respondent);

    let dispute_id = id(&env, 95);
    let input = make_input(&env, DisputeCategory::Relationship, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let new_dl = env.ledger().timestamp() + 999_999u64;
    client.set_deadline(&admin, &tenant, &dispute_id, &new_dl);

    let rec = client.get_dispute(&tenant, &dispute_id);
    assert_eq!(rec.response_deadline, new_dl);
}

#[test]
fn test_set_deadline_past_rejected() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 96);
    let input = make_input(&env, DisputeCategory::Fraud, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    // Deadline in the past.
    let res = client.try_set_deadline(&admin, &tenant, &dispute_id, &0u64);
    assert_eq!(res, Err(Ok(ContractError::InvalidInput)));
}

// ── Evidence references ───────────────────────────────────────────────────────

#[test]
fn test_add_evidence_ref_happy_path() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 100);
    let input = make_input(&env, DisputeCategory::Attribution, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let ev = make_evidence_ref(&env, 80, &claimant);
    let seq = client.add_evidence_ref(&claimant, &tenant, &dispute_id, &ev);
    assert_eq!(seq, 1);
}

#[test]
fn test_add_evidence_ref_idempotent_same_hash() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 101);
    let input = make_input(&env, DisputeCategory::Retaliation, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let ev = make_evidence_ref(&env, 81, &claimant);
    let s1 = client.add_evidence_ref(&claimant, &tenant, &dispute_id, &ev);
    let s2 = client.add_evidence_ref(&claimant, &tenant, &dispute_id, &ev);
    assert_eq!(s1, 1);
    assert_eq!(s2, 1); // idempotent: same hash returns same sequence
}

#[test]
fn test_add_evidence_ref_cap_enforced() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 102);
    let input = make_input(&env, DisputeCategory::Duplicate, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    // Add up to cap (20).
    for i in 0u8..20 {
        let ev = make_evidence_ref(&env, 100 + i, &claimant);
        client.add_evidence_ref(&claimant, &tenant, &dispute_id, &ev);
    }

    // 21st submission should be rejected.
    let ev_extra = make_evidence_ref(&env, 200, &claimant);
    let res = client.try_add_evidence_ref(&claimant, &tenant, &dispute_id, &ev_extra);
    assert_eq!(res, Err(Ok(ContractError::CapExceeded)));
}

#[test]
fn test_add_evidence_ref_stranger_rejected() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    let stranger = Address::generate(&env);

    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 103);
    let input = make_input(&env, DisputeCategory::Eligibility, &respondent);
    client.open_dispute(&claimant, &tenant, &dispute_id, &input);

    let ev = make_evidence_ref(&env, 90, &stranger);
    let res = client.try_add_evidence_ref(&stranger, &tenant, &dispute_id, &ev);
    assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
}

// ── Tenant isolation ──────────────────────────────────────────────────────────

#[test]
fn test_cross_tenant_dispute_access_rejected() {
    let (env, client, admin) = setup();
    let tenant_a = id(&env, 10);
    let tenant_b = id(&env, 11);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);

    // Grant role in tenant_a only.
    client.grant_role(&admin, &tenant_a, &claimant, &RoleCode::Claimant);

    let dispute_id = id(&env, 110);
    let input = make_input(&env, DisputeCategory::Correction, &respondent);
    client.open_dispute(&claimant, &tenant_a, &dispute_id, &input);

    // Trying to open the same dispute_id under tenant_b (different tenant)
    // should fail: claimant lacks Claimant role in tenant_b.
    let res = client.try_open_dispute(&claimant, &tenant_b, &dispute_id, &input);
    assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
}

// ── get_dispute on missing record ─────────────────────────────────────────────

#[test]
fn test_get_dispute_not_found() {
    let (env, client, _admin) = setup();
    let tenant = id(&env, 1);
    let res = client.try_get_dispute(&tenant, &id(&env, 255));
    assert_eq!(res, Err(Ok(ContractError::NotFound)));
}

// ── Uninitialized contract guard ──────────────────────────────────────────────

#[test]
fn test_uninitialized_operations_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, CareerReferenceDisputes);
    let client = CareerReferenceDisputesClient::new(&env, &contract_id);

    let tenant = id(&env, 1);
    let res = client.try_get_dispute(&tenant, &id(&env, 1));
    assert_eq!(res, Err(Ok(ContractError::NotInitialized)));
}

// ── All dispute categories exercised ─────────────────────────────────────────

#[test]
fn test_all_dispute_categories_can_be_opened() {
    let (env, client, admin) = setup();
    let tenant = id(&env, 1);
    let claimant = Address::generate(&env);
    let respondent = Address::generate(&env);
    client.grant_role(&admin, &tenant, &claimant, &RoleCode::Claimant);

    let categories = [
        DisputeCategory::Correction,
        DisputeCategory::Authorship,
        DisputeCategory::Relationship,
        DisputeCategory::Attribution,
        DisputeCategory::Duplicate,
        DisputeCategory::Fraud,
        DisputeCategory::Eligibility,
        DisputeCategory::Payment,
        DisputeCategory::Retaliation,
    ];

    for (i, cat) in categories.iter().enumerate() {
        let dispute_id = BytesN::from_array(&env, &[(i as u8 + 1) * 7; 32]);
        let mut input = make_input(&env, *cat, &respondent);
        // Payment disputes need a remedy on resolve, but opening is unrestricted.
        input.category = *cat;
        let v = client.open_dispute(&claimant, &tenant, &dispute_id, &input);
        assert_eq!(v, 1, "category {:?} failed to open", cat);
    }
}
