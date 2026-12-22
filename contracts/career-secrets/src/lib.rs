#![no_std]
//! CAREER-114: Career secrets and sensitive-field commitment registry.
//!
//! # Purpose
//! Classify and protect provider tokens, contact details, accommodation data,
//! identity references, private notes, evidence keys, and payout references for
//! the Career Launchpad and Talent Marketplace.
//!
//! # Privacy model
//! **Private payloads never enter this contract.** The caller computes a
//! commitment (`sha256(salt || canonical_field_json)`) off-chain, records it
//! here, and keeps both the plaintext and the salt in an off-chain secret store.
//! The contract stores only:
//!   - the 32-byte `FieldClass` tag (which class of sensitive data this is),
//!   - the 32-byte commitment,
//!   - version, state, tenant, actor, reason-hash and timestamp metadata.
//!
//! Nothing that enters an event or public ledger entry can be used to recover
//! the original value.
//!
//! # Auth model  (deny-by-default)
//! - **Admin**: initializes the registry, grants/revokes operators per tenant.
//! - **Operator**: registers, rotates, and voids commitments inside its tenant.
//! - No role can read another tenant's data via this contract (keys are
//!   namespaced by `(tenant_id, field_id)`).
//!
//! # Replay protection
//! Every mutating call carries a per-operator nonce. The nonce must equal
//! `next_nonce(operator)` and advances only on success; a replayed or
//! out-of-order call fails with `BadNonce`.
//!
//! # Upgrade compatibility
//! `SCHEMA_VERSION` is stored at initialization and bumped on upgrade; a
//! migrator must increment it and all stored structs carry a version field for
//! forward compatibility.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

#[cfg(test)]
mod tests;

// ── TTL constants (ledgers) ──────────────────────────────────────────────────
/// Minimum TTL before extension: ~30 days at 5 s/ledger.
const TTL_MIN: u32 = 518_400;
/// Maximum TTL extended to: ~60 days.
const TTL_MAX: u32 = 1_036_800;

// ── Cardinality bounds ───────────────────────────────────────────────────────
/// Maximum outstanding commitments per (tenant, field_class) pair.
pub const MAX_PER_CLASS: u32 = 1_024;
/// Maximum total commitments across all tenants.
pub const MAX_TOTAL: u32 = 50_000;
/// Maximum version number before wrap (practical ceiling for a credential).
pub const MAX_VERSION: u32 = 1_024;

pub const SCHEMA_VERSION: u32 = 1;

// ── Field classification ─────────────────────────────────────────────────────
/// Every sensitive field type the Career platform handles.
/// Stored as a u32 tag so the on-chain key is a fixed-size integer, not a
/// string that could be misread.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldClass {
    /// OAuth / API tokens for 3rd-party career service integrations.
    ProviderToken = 1,
    /// Candidate or employer contact details (email, phone, address).
    ContactDetail = 2,
    /// Reasonable-accommodation requests and supporting documentation.
    AccommodationData = 3,
    /// References to identity documents (passport, national ID, visa).
    IdentityReference = 4,
    /// Internal recruiter / hiring-manager notes about a candidate.
    PrivateNote = 5,
    /// Keys or references to signed evidence files (background check, etc.).
    EvidenceKey = 6,
    /// Bank account / wallet / payout routing references.
    PayoutReference = 7,
}

// ── Commitment lifecycle ─────────────────────────────────────────────────────
/// A `SecretCommitment` moves through a linear lifecycle.
/// Terminal states are `Voided` and (after re-keying) `Rotated`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitmentState {
    /// Registered; the commitment is live.
    Active = 1,
    /// Superseded by a rotation (new commitment for the same field).
    Rotated = 2,
    /// Permanently invalidated; no further transitions.
    Voided = 3,
}

// ── Core data structures ─────────────────────────────────────────────────────
/// On-chain commitment record. No plaintext field value is ever stored here.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SecretCommitment {
    /// Tenant that owns this record.
    pub tenant_id: BytesN<32>,
    /// Caller-assigned opaque identifier for this field instance.
    pub field_id: BytesN<32>,
    /// Classification of the sensitive field.
    pub field_class: FieldClass,
    /// `sha256(salt || canonical_field_json)` computed off-chain.
    pub commitment: BytesN<32>,
    /// Lifecycle state.
    pub state: CommitmentState,
    /// Strictly increasing version; starts at 1 on registration.
    pub version: u32,
    /// Wall-clock timestamp of the last state change.
    pub updated_at: u64,
}

/// Audit entry appended on every state change.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditEntry {
    pub actor: Address,
    /// `sha256(reason_text)` supplied by the caller; keeps free-text off-chain.
    pub reason_hash: BytesN<32>,
    pub time: u64,
    pub state: CommitmentState,
    pub version: u32,
}

// ── Storage keys ─────────────────────────────────────────────────────────────
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// Registry admin.
    Admin,
    /// Schema version installed at initialization.
    SchemaVersion,
    /// Total commitment count (across all tenants).
    TotalCount,
    /// Count per (tenant, field_class).
    ClassCount(BytesN<32>, FieldClass),
    /// Whether an operator is active for a tenant.
    Operator(BytesN<32>, Address),
    /// Per-operator nonce for replay protection.
    Nonce(Address),
    /// The commitment record itself.
    Commitment(BytesN<32>, BytesN<32>),
    /// Audit history indexed by (tenant_id, field_id, version).
    Audit(BytesN<32>, BytesN<32>, u32),
}

// ── Errors ───────────────────────────────────────────────────────────────────
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// Contract has not been initialized.
    NotInitialized = 1,
    /// `initialize` called more than once.
    AlreadyInitialized = 2,
    /// Caller lacks the required role.
    Unauthorized = 3,
    /// Record not found.
    NotFound = 4,
    /// A commitment with this `(tenant_id, field_id)` already exists.
    AlreadyExists = 5,
    /// Argument out of range or logically invalid.
    InvalidInput = 6,
    /// Transition not allowed from current state.
    InvalidState = 7,
    /// `expected_version` does not match stored version.
    VersionConflict = 8,
    /// Nonce does not match `next_nonce(operator)`.
    BadNonce = 9,
    /// A storage cardinality bound was reached.
    CapExceeded = 10,
    /// Arithmetic overflow in internal counter.
    Overflow = 11,
    /// The commitment argument is the zero hash (a sentinel / no-op value).
    ZeroCommitment = 12,
    /// Caller's tenant does not match the record's tenant.
    TenantMismatch = 13,
}

// ── Contract ─────────────────────────────────────────────────────────────────
#[contract]
pub struct CareerSecrets;

#[contractimpl]
impl CareerSecrets {
    // ── Initialization ───────────────────────────────────────────────────────

    /// One-time setup. Caller becomes the admin. Idempotent calls are rejected.
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .set(&DataKey::SchemaVersion, &SCHEMA_VERSION);
        env.storage().instance().set(&DataKey::TotalCount, &0u32);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        env.events()
            .publish((symbol_short!("cs_init"),), (admin, SCHEMA_VERSION));
        Ok(())
    }

    // ── Operator management ──────────────────────────────────────────────────

    /// Grant or revoke operator access within a specific tenant.
    /// Only the admin may call this.
    pub fn set_operator(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        operator: Address,
        active: bool,
    ) -> Result<(), Error> {
        require_admin(&env, &admin)?;
        let key = DataKey::Operator(tenant_id.clone(), operator.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events()
            .publish((symbol_short!("cs_op"),), (tenant_id, operator, active));
        Ok(())
    }

    // ── Commitment lifecycle ─────────────────────────────────────────────────

    /// Register a new commitment for a sensitive field.
    ///
    /// The caller (operator) must already hold an operator grant for `tenant_id`.
    /// `commitment` must be `sha256(salt || canonical_field_json)` computed
    /// off-chain; the zero hash is rejected as an accidental no-op sentinel.
    ///
    /// `nonce` must equal `next_nonce(operator)` and advances on success.
    pub fn register(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        field_id: BytesN<32>,
        field_class: FieldClass,
        commitment: BytesN<32>,
        reason_hash: BytesN<32>,
        nonce: u64,
    ) -> Result<SecretCommitment, Error> {
        require_operator(&env, &operator, &tenant_id)?;
        validate_commitment(&env, &commitment)?;
        consume_nonce(&env, &operator, nonce)?;

        let ck = DataKey::Commitment(tenant_id.clone(), field_id.clone());
        if env.storage().persistent().has(&ck) {
            return Err(Error::AlreadyExists);
        }
        check_caps(&env, &tenant_id, &field_class)?;

        let now = env.ledger().timestamp();
        let record = SecretCommitment {
            tenant_id: tenant_id.clone(),
            field_id: field_id.clone(),
            field_class,
            commitment: commitment.clone(),
            state: CommitmentState::Active,
            version: 1,
            updated_at: now,
        };
        store_commitment(&env, &ck, &record);
        increment_counts(&env, &tenant_id, &field_class)?;

        let audit = AuditEntry {
            actor: operator.clone(),
            reason_hash: reason_hash.clone(),
            time: now,
            state: CommitmentState::Active,
            version: 1,
        };
        store_audit(&env, &tenant_id, &field_id, 1, &audit);

        env.events().publish(
            (symbol_short!("cs_reg"),),
            (
                tenant_id,
                field_id,
                field_class,
                CommitmentState::Active,
                1u32,
            ),
        );
        Ok(record)
    }

    /// Rotate the commitment for a field (re-key / re-encrypt).
    ///
    /// `expected_version` must match the stored version; the new commitment
    /// must differ from the current one (a no-op rotation is rejected).
    /// The state must be `Active`; a rotated record lands back in `Active`
    /// with an incremented version.
    pub fn rotate(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        field_id: BytesN<32>,
        new_commitment: BytesN<32>,
        reason_hash: BytesN<32>,
        expected_version: u32,
        nonce: u64,
    ) -> Result<SecretCommitment, Error> {
        require_operator(&env, &operator, &tenant_id)?;
        validate_commitment(&env, &new_commitment)?;
        consume_nonce(&env, &operator, nonce)?;

        let ck = DataKey::Commitment(tenant_id.clone(), field_id.clone());
        let mut record: SecretCommitment =
            env.storage().persistent().get(&ck).ok_or(Error::NotFound)?;

        if record.tenant_id != tenant_id {
            return Err(Error::TenantMismatch);
        }
        if record.state != CommitmentState::Active {
            return Err(Error::InvalidState);
        }
        if record.version != expected_version {
            return Err(Error::VersionConflict);
        }
        if record.commitment == new_commitment {
            return Err(Error::InvalidInput);
        }

        let new_version = record.version.checked_add(1).ok_or(Error::Overflow)?;
        if new_version > MAX_VERSION {
            return Err(Error::CapExceeded);
        }

        record.commitment = new_commitment;
        // State stays Active; previous state was Rotated (the old value is gone,
        // only the new commitment survives).
        record.state = CommitmentState::Active;
        record.version = new_version;
        record.updated_at = env.ledger().timestamp();
        store_commitment(&env, &ck, &record);

        let audit = AuditEntry {
            actor: operator.clone(),
            reason_hash,
            time: record.updated_at,
            state: CommitmentState::Rotated,
            version: new_version,
        };
        store_audit(&env, &tenant_id, &field_id, new_version, &audit);

        env.events().publish(
            (symbol_short!("cs_rot"),),
            (tenant_id, field_id, record.field_class, new_version),
        );
        Ok(record)
    }

    /// Permanently void a commitment.
    ///
    /// This is a terminal operation. The record is kept for audit purposes
    /// but no further mutations are allowed. Use this when a provider token
    /// is revoked, a contact reference is deleted by the user, or an identity
    /// reference is superseded by an erasure request.
    pub fn void(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        field_id: BytesN<32>,
        reason_hash: BytesN<32>,
        expected_version: u32,
        nonce: u64,
    ) -> Result<SecretCommitment, Error> {
        require_operator(&env, &operator, &tenant_id)?;
        consume_nonce(&env, &operator, nonce)?;

        let ck = DataKey::Commitment(tenant_id.clone(), field_id.clone());
        let mut record: SecretCommitment =
            env.storage().persistent().get(&ck).ok_or(Error::NotFound)?;

        if record.tenant_id != tenant_id {
            return Err(Error::TenantMismatch);
        }
        if record.state == CommitmentState::Voided {
            return Err(Error::InvalidState);
        }
        if record.version != expected_version {
            return Err(Error::VersionConflict);
        }

        let new_version = record.version.checked_add(1).ok_or(Error::Overflow)?;
        record.state = CommitmentState::Voided;
        record.version = new_version;
        // Zero out the commitment: the value is gone and so is the hash.
        record.commitment = BytesN::from_array(&env, &[0u8; 32]);
        record.updated_at = env.ledger().timestamp();
        store_commitment(&env, &ck, &record);

        let audit = AuditEntry {
            actor: operator.clone(),
            reason_hash,
            time: record.updated_at,
            state: CommitmentState::Voided,
            version: new_version,
        };
        store_audit(&env, &tenant_id, &field_id, new_version, &audit);

        env.events().publish(
            (symbol_short!("cs_void"),),
            (tenant_id, field_id, record.field_class, new_version),
        );
        Ok(record)
    }

    // ── Read-only queries ────────────────────────────────────────────────────

    /// Fetch the current commitment record for a field. Returns `None` if
    /// unregistered. No auth gate — commitment hashes are public by design;
    /// plaintext values are never stored here.
    pub fn get_commitment(
        env: Env,
        tenant_id: BytesN<32>,
        field_id: BytesN<32>,
    ) -> Option<SecretCommitment> {
        env.storage()
            .persistent()
            .get(&DataKey::Commitment(tenant_id, field_id))
    }

    /// Fetch a specific audit entry. Returns `None` if the version does not
    /// exist (e.g. version 0, or beyond the current version).
    pub fn get_audit(
        env: Env,
        tenant_id: BytesN<32>,
        field_id: BytesN<32>,
        version: u32,
    ) -> Option<AuditEntry> {
        env.storage()
            .persistent()
            .get(&DataKey::Audit(tenant_id, field_id, version))
    }

    /// Verify that a given commitment matches the latest stored one.
    /// Returns `false` for unknown or voided fields.
    pub fn verify(
        env: Env,
        tenant_id: BytesN<32>,
        field_id: BytesN<32>,
        commitment: BytesN<32>,
    ) -> bool {
        let Some(record): Option<SecretCommitment> = env
            .storage()
            .persistent()
            .get(&DataKey::Commitment(tenant_id, field_id))
        else {
            return false;
        };
        record.state == CommitmentState::Active && record.commitment == commitment
    }

    /// Return the next expected nonce for an operator.
    pub fn next_nonce(env: Env, operator: Address) -> u64 {
        env.storage()
            .persistent()
            .get(&DataKey::Nonce(operator))
            .unwrap_or(0)
    }

    /// Whether an operator holds an active grant for a tenant.
    pub fn is_operator(env: Env, tenant_id: BytesN<32>, operator: Address) -> bool {
        env.storage()
            .persistent()
            .get(&DataKey::Operator(tenant_id, operator))
            .unwrap_or(false)
    }

    /// Total commitment count across all tenants.
    pub fn total_count(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::TotalCount)
            .unwrap_or(0)
    }

    /// Commitment count for a (tenant, field_class) pair.
    pub fn class_count(env: Env, tenant_id: BytesN<32>, field_class: FieldClass) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey::ClassCount(tenant_id, field_class))
            .unwrap_or(0)
    }

    /// Current schema version.
    pub fn schema_version(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::SchemaVersion)
            .unwrap_or(0)
    }
}

// ── Internal helpers ─────────────────────────────────────────────────────────

/// Verify the caller is the stored admin and require their auth signature.
fn require_admin(env: &Env, admin: &Address) -> Result<(), Error> {
    let stored: Address = env
        .storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)?;
    if &stored != admin {
        return Err(Error::Unauthorized);
    }
    admin.require_auth();
    Ok(())
}

/// Verify the caller is an active operator for the given tenant.
fn require_operator(env: &Env, operator: &Address, tenant_id: &BytesN<32>) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) {
        return Err(Error::NotInitialized);
    }
    operator.require_auth();
    let active: bool = env
        .storage()
        .persistent()
        .get(&DataKey::Operator(tenant_id.clone(), operator.clone()))
        .unwrap_or(false);
    if !active {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

/// Reject the zero hash (used as a sentinel in void; callers must not submit it
/// as a live commitment).
fn validate_commitment(env: &Env, commitment: &BytesN<32>) -> Result<(), Error> {
    if commitment == &BytesN::from_array(env, &[0u8; 32]) {
        return Err(Error::ZeroCommitment);
    }
    Ok(())
}

/// Check and advance the per-operator nonce. Fails on mismatch without
/// advancing, so a replayed or out-of-order call cannot take effect.
fn consume_nonce(env: &Env, operator: &Address, nonce: u64) -> Result<(), Error> {
    let key = DataKey::Nonce(operator.clone());
    let expected: u64 = env.storage().persistent().get(&key).unwrap_or(0);
    if nonce != expected {
        return Err(Error::BadNonce);
    }
    let next = nonce.checked_add(1).ok_or(Error::Overflow)?;
    env.storage().persistent().set(&key, &next);
    env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
    Ok(())
}

/// Check both the per-class and global cardinality caps before inserting.
fn check_caps(env: &Env, tenant_id: &BytesN<32>, field_class: &FieldClass) -> Result<(), Error> {
    let class_key = DataKey::ClassCount(tenant_id.clone(), *field_class);
    let class_count: u32 = env
        .storage()
        .persistent()
        .get(&class_key)
        .unwrap_or(0);
    if class_count >= MAX_PER_CLASS {
        return Err(Error::CapExceeded);
    }
    let total: u32 = env
        .storage()
        .instance()
        .get(&DataKey::TotalCount)
        .unwrap_or(0);
    if total >= MAX_TOTAL {
        return Err(Error::CapExceeded);
    }
    Ok(())
}

/// Increment both the per-class and global counters after a successful insert.
fn increment_counts(env: &Env, tenant_id: &BytesN<32>, field_class: &FieldClass) -> Result<(), Error> {
    let class_key = DataKey::ClassCount(tenant_id.clone(), *field_class);
    let cc: u32 = env.storage().persistent().get(&class_key).unwrap_or(0);
    let new_cc = cc.checked_add(1).ok_or(Error::Overflow)?;
    env.storage().persistent().set(&class_key, &new_cc);
    env.storage()
        .persistent()
        .extend_ttl(&class_key, TTL_MIN, TTL_MAX);

    let total: u32 = env.storage().instance().get(&DataKey::TotalCount).unwrap_or(0);
    let new_total = total.checked_add(1).ok_or(Error::Overflow)?;
    env.storage().instance().set(&DataKey::TotalCount, &new_total);
    env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
    Ok(())
}

fn store_commitment(env: &Env, key: &DataKey, record: &SecretCommitment) {
    env.storage().persistent().set(key, record);
    env.storage().persistent().extend_ttl(key, TTL_MIN, TTL_MAX);
}

fn store_audit(
    env: &Env,
    tenant_id: &BytesN<32>,
    field_id: &BytesN<32>,
    version: u32,
    audit: &AuditEntry,
) {
    let key = DataKey::Audit(tenant_id.clone(), field_id.clone(), version);
    env.storage().persistent().set(&key, audit);
    env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
}
