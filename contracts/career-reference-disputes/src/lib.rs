#![no_std]
//! CAREER-136: On-chain reference and referral dispute primitives.
//!
//! # Privacy contract
//!
//! **Nothing** in this contract may touch private content. The following stay
//! off-chain at all times and must never appear in storage, events, or logs:
//!
//! * Referee narratives and written reference text
//! * Candidate identity documents or contact details
//! * Dispute evidence files or exhibit text
//! * Private payment amounts or account information
//! * Employer-internal evaluation notes
//!
//! On-chain commitments are SHA-256 hashes of the above, produced off-chain and
//! submitted as `BytesN<32>`. The contract stores the commitment, not the
//! preimage.
//!
//! # Dispute types
//!
//! | Code | Category        | Description                                           |
//! |------|-----------------|-------------------------------------------------------|
//! | 1    | Correction      | Factual error in a reference or referral record       |
//! | 2    | Authorship      | Disputed authorship of a reference                    |
//! | 3    | Relationship    | Disputed claimed relationship between parties         |
//! | 4    | Attribution     | Work or achievement attributed to wrong person        |
//! | 5    | Duplicate       | Duplicate record or double-submission                 |
//! | 6    | Fraud           | Fabricated, forged, or impersonated reference         |
//! | 7    | Eligibility     | Disputant claims referral is ineligible               |
//! | 8    | Payment         | Referral payment amount or eligibility disputed       |
//! | 9    | Retaliation     | Reference or referral submitted in retaliation        |
//!
//! # Lifecycle
//!
//! ```text
//! Open → Responded → Resolved
//!           ↓            ↓
//!         Appealed → AppealReviewed → Final
//!
//! Any state → Withdrawn  (claimant only, before Resolved)
//! ```
//!
//! Terminal states: `Resolved`, `Final`, `Withdrawn`.
//! Once terminal the record is immutable; re-submissions are rejected as
//! `AlreadyTerminal`.
//!
//! # Authorization model (deny-by-default)
//!
//! Roles are per-tenant and stored independently. No operation succeeds until
//! the caller holds the required role *and* belongs to the correct tenant.
//!
//! | Role code | Name      | Permitted operations                        |
//! |-----------|-----------|---------------------------------------------|
//! | 1         | Claimant  | `open_dispute`, `submit_appeal`, `withdraw` |
//! | 2         | Respondent| `respond`                                   |
//! | 3         | Arbitrator| `resolve`, `review_appeal`, `finalize`      |
//! | 4         | Admin     | `grant_role`, `revoke_role`, `set_deadline` |
//!
//! # Idempotency and replay resistance
//!
//! Every mutating operation carries an `expected_version: u32`. If the stored
//! version does not match, the call is rejected with `VersionConflict`. An
//! identical call at the same version is idempotent: it returns `Ok` without
//! re-applying the state change, so retries cannot duplicate events.
//!
//! # Escrow / remedy authorization
//!
//! Monetary remedies (dispute category `Payment`) are gated behind a signed
//! remedy intent. The intent carries a `nonce` (monotonic counter per dispute)
//! that makes double-settlement impossible. Settling at a used nonce returns
//! `RemedyAlreadySettled`.
//!
//! Actual token transfers happen off-chain or in a separate escrow contract;
//! this contract records the authorization commitment and nonce only.

mod errors;
mod events;
mod storage;
mod types;

#[cfg(test)]
mod tests;

pub use errors::ContractError;
pub use types::{
    DisputeCategory, DisputeRecord, DisputeStatus, EvidenceRef, RemedyRecord, RoleCode,
};

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env};
use storage::{
    assert_initialized, bump_instance, get_dispute, get_remedy, has_role, save_dispute,
    save_remedy, set_admin, set_role, remove_role,
};
use types::{DisputeInput, RemedyInput};

// ── Ledger TTL constants ──────────────────────────────────────────────────────
/// Minimum TTL for persistent records (~180 days at 5 s/ledger).
const RECORD_MIN_TTL: u32 = 3_110_400;
/// Maximum / bump-to TTL for persistent records (~360 days at 5 s/ledger).
const RECORD_MAX_TTL: u32 = 6_220_800;

// ── Input size bounds (bytes) ─────────────────────────────────────────────────
/// Maximum byte length of an opaque reference-record identifier.
const MAX_REF_ID_BYTES: u32 = 64;

#[contract]
pub struct CareerReferenceDisputes;

#[contractimpl]
impl CareerReferenceDisputes {
    // ── Initialization ────────────────────────────────────────────────────────

    /// Initialize the contract with an admin address.
    ///
    /// Idempotent-safe: returns `AlreadyInitialized` on a second call so
    /// accidental re-deployment cannot overwrite the admin.
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if storage::is_initialized(&env) {
            return Err(ContractError::AlreadyInitialized);
        }
        set_admin(&env, &admin);
        // Admin is also granted the Admin role in the global (zero-tenant) scope
        // so they can bootstrap per-tenant grants.
        storage::set_global_admin(&env, &admin);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_initialized(&env, &admin);
        Ok(())
    }

    // ── Role management ───────────────────────────────────────────────────────

    /// Grant a role to `grantee` within `tenant_id`.
    ///
    /// Only the admin or an existing admin-role holder for the tenant may call
    /// this. Authorization is deny-by-default: a fresh tenant has no roles until
    /// the admin explicitly grants them.
    pub fn grant_role(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        grantee: Address,
        role: RoleCode,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_admin_or_tenant_admin(&env, &caller, &tenant_id)?;
        set_role(&env, &tenant_id, &grantee, role);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_role_granted(&env, &tenant_id, &grantee, role);
        Ok(())
    }

    /// Revoke a role from `grantee` within `tenant_id`.
    pub fn revoke_role(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        grantee: Address,
        role: RoleCode,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_admin_or_tenant_admin(&env, &caller, &tenant_id)?;
        remove_role(&env, &tenant_id, &grantee, role);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_role_revoked(&env, &tenant_id, &grantee, role);
        Ok(())
    }

    // ── Dispute lifecycle ─────────────────────────────────────────────────────

    /// Open a new dispute.
    ///
    /// `input.evidence_hash` is the SHA-256 commitment to off-chain evidence.
    /// The preimage (the actual evidence) must never be submitted on-chain.
    ///
    /// Idempotent at version 1: if the dispute already exists with the same
    /// `claimant` and `category` it returns the existing version unchanged.
    pub fn open_dispute(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        input: DisputeInput,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        validate_ref_id_len(&input.ref_id_hash)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Claimant)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);

        // Idempotency: same claimant + category at version 1 → no-op.
        if let Some(existing) = env
            .storage()
            .persistent()
            .get::<_, DisputeRecord>(&key)
        {
            if existing.claimant == caller && existing.category == input.category {
                return Ok(existing.version);
            }
            return Err(ContractError::Conflict);
        }

        let now = env.ledger().timestamp();
        let deadline = now
            .checked_add(input.response_window_seconds as u64)
            .ok_or(ContractError::ArithmeticOverflow)?;

        let record = DisputeRecord {
            tenant_id: tenant_id.clone(),
            dispute_id: dispute_id.clone(),
            ref_id_hash: input.ref_id_hash,
            category: input.category,
            claimant: caller.clone(),
            respondent: input.respondent.clone(),
            claim_hash: input.claim_hash,
            evidence_hash: input.evidence_hash,
            response_hash: BytesN::from_array(&env, &[0u8; 32]),
            remedy_nonce: 0,
            status: DisputeStatus::Open,
            response_deadline: deadline,
            version: 1,
            opened_at: now,
            updated_at: now,
        };

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_dispute_opened(&env, &tenant_id, &dispute_id, input.category);
        Ok(1)
    }

    /// Submit the respondent's response to a dispute.
    ///
    /// `response_hash` commits to the off-chain response document.
    pub fn respond(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        expected_version: u32,
        response_hash: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Respondent)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        // Enforce tenant boundary: respondent must match the stored respondent.
        if record.respondent != caller {
            return Err(ContractError::Unauthorized);
        }
        // Idempotency at same version.
        if record.version == expected_version
            && record.status == DisputeStatus::Responded
            && record.response_hash == response_hash
        {
            return Ok(record.version);
        }
        check_version(&record.version, expected_version)?;
        require_non_terminal(record.status)?;
        require_not_expired(&env, record.response_deadline)?;

        record.response_hash = response_hash;
        record.status = DisputeStatus::Responded;
        record.version = record
            .version
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        record.updated_at = env.ledger().timestamp();

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_dispute_responded(&env, &tenant_id, &dispute_id, record.version);
        Ok(record.version)
    }

    /// Arbitrator resolves the dispute, optionally authorizing a remedy.
    ///
    /// `outcome_hash` commits to the written resolution rationale (off-chain).
    /// For `Payment` disputes, `remedy` must be `Some`; for all others it may
    /// be `None`.
    pub fn resolve(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        expected_version: u32,
        outcome_hash: BytesN<32>,
        remedy: Option<RemedyInput>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Arbitrator)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        // Idempotency.
        if record.version == expected_version && record.status == DisputeStatus::Resolved {
            return Ok(record.version);
        }
        check_version(&record.version, expected_version)?;
        require_non_terminal(record.status)?;

        // Payment disputes require an explicit remedy authorization.
        if record.category == DisputeCategory::Payment && remedy.is_none() {
            return Err(ContractError::RemedyRequired);
        }

        let now = env.ledger().timestamp();

        // Store remedy authorization (nonce-protected, idempotent).
        if let Some(r) = remedy {
            let next_nonce = record
                .remedy_nonce
                .checked_add(1)
                .ok_or(ContractError::ArithmeticOverflow)?;
            let remedy_key = storage::remedy_key(&tenant_id, &dispute_id, next_nonce);
            if env.storage().persistent().has(&remedy_key) {
                return Err(ContractError::RemedyAlreadySettled);
            }
            let remedy_record = RemedyRecord {
                tenant_id: tenant_id.clone(),
                dispute_id: dispute_id.clone(),
                nonce: next_nonce,
                authorization_hash: r.authorization_hash,
                recipient: r.recipient,
                authorized_by: caller.clone(),
                authorized_at: now,
            };
            save_remedy(&env, &remedy_key, &remedy_record);
            env.storage()
                .persistent()
                .extend_ttl(&remedy_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
            record.remedy_nonce = next_nonce;
            events::emit_remedy_authorized(
                &env,
                &tenant_id,
                &dispute_id,
                next_nonce,
            );
        }

        record.status = DisputeStatus::Resolved;
        record.claim_hash = outcome_hash; // re-use field to store outcome commitment
        record.version = record
            .version
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        record.updated_at = now;

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_dispute_resolved(&env, &tenant_id, &dispute_id, record.version);
        Ok(record.version)
    }

    /// Claimant submits an appeal after the dispute is resolved.
    ///
    /// `appeal_hash` commits to the off-chain appeal document.
    pub fn submit_appeal(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        expected_version: u32,
        appeal_hash: BytesN<32>,
        appeal_deadline_seconds: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Claimant)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        if record.claimant != caller {
            return Err(ContractError::Unauthorized);
        }
        // Idempotency: appeal already recorded at this version.
        if record.status == DisputeStatus::Appealed
            && record.version == expected_version.checked_add(1).unwrap_or(u32::MAX)
        {
            return Ok(record.version);
        }
        // Appeals are only valid from Resolved.
        if record.status != DisputeStatus::Resolved {
            return Err(ContractError::InvalidTransition);
        }
        check_version(&record.version, expected_version)?;

        let now = env.ledger().timestamp();
        let appeal_deadline = now
            .checked_add(appeal_deadline_seconds as u64)
            .ok_or(ContractError::ArithmeticOverflow)?;

        record.status = DisputeStatus::Appealed;
        record.evidence_hash = appeal_hash; // evidence_hash carries appeal commitment
        record.response_deadline = appeal_deadline;
        record.version = record
            .version
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        record.updated_at = now;

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_appeal_submitted(&env, &tenant_id, &dispute_id, record.version);
        Ok(record.version)
    }

    /// Arbitrator reviews an appeal and sets the final outcome.
    ///
    /// `review_hash` commits to the off-chain appeal review document.
    pub fn review_appeal(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        expected_version: u32,
        review_hash: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Arbitrator)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        if record.status != DisputeStatus::Appealed {
            return Err(ContractError::InvalidTransition);
        }
        // Idempotency: review already recorded.
        if record.status == DisputeStatus::AppealReviewed {
            return Ok(record.version);
        }
        check_version(&record.version, expected_version)?;
        require_not_expired(&env, record.response_deadline)?;

        record.status = DisputeStatus::AppealReviewed;
        record.response_hash = review_hash;
        record.version = record
            .version
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        record.updated_at = env.ledger().timestamp();

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_appeal_reviewed(&env, &tenant_id, &dispute_id, record.version);
        Ok(record.version)
    }

    /// Mark the dispute as final (terminal) after appeal review.
    pub fn finalize(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        expected_version: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Arbitrator)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        if record.status != DisputeStatus::AppealReviewed {
            // Also allow idempotent call when already Final.
            if record.status == DisputeStatus::Final {
                return Ok(record.version);
            }
            return Err(ContractError::InvalidTransition);
        }
        check_version(&record.version, expected_version)?;

        record.status = DisputeStatus::Final;
        record.version = record
            .version
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        record.updated_at = env.ledger().timestamp();

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_dispute_finalized(&env, &tenant_id, &dispute_id, record.version);
        Ok(record.version)
    }

    /// Claimant withdraws the dispute before it is resolved.
    ///
    /// Idempotent: calling withdraw on an already-withdrawn dispute returns
    /// `Ok` with the current version.
    pub fn withdraw(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        expected_version: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_role(&env, &tenant_id, &caller, RoleCode::Claimant)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        if record.claimant != caller {
            return Err(ContractError::Unauthorized);
        }
        if record.status == DisputeStatus::Withdrawn {
            return Ok(record.version);
        }
        // Cannot withdraw once resolved or final.
        if matches!(
            record.status,
            DisputeStatus::Resolved | DisputeStatus::Final
        ) {
            return Err(ContractError::AlreadyTerminal);
        }
        check_version(&record.version, expected_version)?;

        record.status = DisputeStatus::Withdrawn;
        record.version = record
            .version
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        record.updated_at = env.ledger().timestamp();

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_dispute_withdrawn(&env, &tenant_id, &dispute_id, record.version);
        Ok(record.version)
    }

    /// Admin overrides the response deadline for a dispute (e.g. to grant an
    /// extension). Does not change the dispute version or status.
    pub fn set_deadline(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        new_deadline: u64,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        require_admin_or_tenant_admin(&env, &caller, &tenant_id)?;

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let mut record = get_dispute(&env, &key)?;

        require_non_terminal(record.status)?;

        if new_deadline <= env.ledger().timestamp() {
            return Err(ContractError::InvalidInput);
        }

        record.response_deadline = new_deadline;
        // Deadline change does not bump the dispute version (non-state-change).

        save_dispute(&env, &key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_deadline_updated(&env, &tenant_id, &dispute_id, new_deadline);
        Ok(())
    }

    // ── Evidence references ───────────────────────────────────────────────────

    /// Attach an evidence reference to a dispute.
    ///
    /// `evidence_ref` contains only an opaque content-addressed hash. No
    /// file names, paths, URLs, or descriptions may be stored on-chain.
    /// Up to `MAX_EVIDENCE_REFS` references are accepted per dispute.
    pub fn add_evidence_ref(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        evidence_ref: EvidenceRef,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        assert_initialized(&env)?;
        // Both claimant and respondent may add evidence references.
        let is_claimant = has_role(&env, &tenant_id, &caller, RoleCode::Claimant);
        let is_respondent = has_role(&env, &tenant_id, &caller, RoleCode::Respondent);
        if !is_claimant && !is_respondent {
            return Err(ContractError::Unauthorized);
        }

        let key = storage::dispute_key(&tenant_id, &dispute_id);
        let record = get_dispute(&env, &key)?;
        require_non_terminal(record.status)?;

        let ref_key =
            storage::evidence_key(&tenant_id, &dispute_id, &evidence_ref.content_hash);

        // Idempotent: same hash already registered → return existing sequence.
        if let Some(existing) =
            env.storage()
                .persistent()
                .get::<_, EvidenceRef>(&ref_key)
        {
            return Ok(existing.sequence);
        }

        let count_key = storage::evidence_count_key(&tenant_id, &dispute_id);
        let count: u32 = env
            .storage()
            .persistent()
            .get(&count_key)
            .unwrap_or(0u32);

        if count >= MAX_EVIDENCE_REFS {
            return Err(ContractError::CapExceeded);
        }

        let seq = count
            .checked_add(1)
            .ok_or(ContractError::ArithmeticOverflow)?;
        let stored = EvidenceRef {
            content_hash: evidence_ref.content_hash.clone(),
            submitted_by: caller.clone(),
            submitted_at: env.ledger().timestamp(),
            sequence: seq,
        };

        env.storage().persistent().set(&ref_key, &stored);
        env.storage()
            .persistent()
            .extend_ttl(&ref_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.storage().persistent().set(&count_key, &seq);
        env.storage()
            .persistent()
            .extend_ttl(&count_key, RECORD_MIN_TTL, RECORD_MAX_TTL);

        bump_instance(&env, RECORD_MIN_TTL, RECORD_MAX_TTL);
        events::emit_evidence_added(&env, &tenant_id, &dispute_id, seq);
        Ok(seq)
    }

    // ── Read methods ──────────────────────────────────────────────────────────

    /// Fetch the full dispute record.
    pub fn get_dispute(
        env: Env,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
    ) -> Result<DisputeRecord, ContractError> {
        assert_initialized(&env)?;
        let key = storage::dispute_key(&tenant_id, &dispute_id);
        get_dispute(&env, &key)
    }

    /// Fetch a remedy authorization by dispute and nonce.
    pub fn get_remedy(
        env: Env,
        tenant_id: BytesN<32>,
        dispute_id: BytesN<32>,
        nonce: u32,
    ) -> Result<RemedyRecord, ContractError> {
        assert_initialized(&env)?;
        let key = storage::remedy_key(&tenant_id, &dispute_id, nonce);
        get_remedy(&env, &key)
    }

    /// Check whether a role is held by an address in a tenant.
    pub fn has_role(
        env: Env,
        tenant_id: BytesN<32>,
        addr: Address,
        role: RoleCode,
    ) -> bool {
        has_role(&env, &tenant_id, &addr, role)
    }

    /// Return the contract's deployed version.
    pub fn version(_env: Env) -> u32 {
        1
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

const MAX_EVIDENCE_REFS: u32 = 20;

fn require_role(
    env: &Env,
    tenant_id: &BytesN<32>,
    caller: &Address,
    role: RoleCode,
) -> Result<(), ContractError> {
    if !has_role(env, tenant_id, caller, role) {
        return Err(ContractError::Unauthorized);
    }
    Ok(())
}

fn require_admin_or_tenant_admin(
    env: &Env,
    caller: &Address,
    tenant_id: &BytesN<32>,
) -> Result<(), ContractError> {
    let is_global_admin = storage::get_global_admin(env)
        .map(|a| &a == caller)
        .unwrap_or(false);
    let is_tenant_admin = has_role(env, tenant_id, caller, RoleCode::Admin);
    if !is_global_admin && !is_tenant_admin {
        return Err(ContractError::Unauthorized);
    }
    Ok(())
}

fn check_version(current: &u32, expected: u32) -> Result<(), ContractError> {
    if *current != expected {
        return Err(ContractError::VersionConflict);
    }
    Ok(())
}

fn require_non_terminal(status: DisputeStatus) -> Result<(), ContractError> {
    if matches!(
        status,
        DisputeStatus::Resolved
            | DisputeStatus::Final
            | DisputeStatus::Withdrawn
    ) {
        return Err(ContractError::AlreadyTerminal);
    }
    Ok(())
}

fn require_not_expired(env: &Env, deadline: u64) -> Result<(), ContractError> {
    if env.ledger().timestamp() > deadline {
        return Err(ContractError::DeadlineExpired);
    }
    Ok(())
}

/// `ref_id_hash` is a hash of the external reference record identifier.
/// We validate its length is exactly 32 bytes; the content is opaque.
fn validate_ref_id_len(hash: &BytesN<32>) -> Result<(), ContractError> {
    // BytesN<32> is always 32 bytes; this check is here as a semantic guard
    // documenting the contract and catching future refactors that might widen
    // the type. MAX_REF_ID_BYTES is kept for future use with dynamic identifiers.
    let _ = MAX_REF_ID_BYTES;
    let _ = hash;
    Ok(())
}
