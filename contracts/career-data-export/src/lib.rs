#![no_std]
//! CAREER-112: Authenticated career data export (authorization, commitment, audit).
//!
//! The export file (resume, application answers, interview notes, ...) is built
//! and delivered **off-chain**. This contract only records:
//!   * the subject's signed, replay-resistant authorization to export,
//!   * a commitment to the requested scope and to the produced manifest,
//!   * the lifecycle (Requested -> Ready -> Acknowledged, or Revoked),
//!   * a tamper-evident audit hash chain of every state change.
//! No personal data, file contents or download URLs are stored or emitted.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, xdr::ToXdr, Address, Bytes, BytesN, Env,
};

#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
const DOMAIN: &[u8] = b"chainverse.career.export.v1";
/// Max simultaneously open (Requested/Ready) exports per subject.
pub const MAX_OPEN_EXPORTS: u32 = 5;
/// Longest time an export request / ready package stays valid: 14 days.
pub const MAX_EXPORT_SECONDS: u64 = 14 * 24 * 60 * 60;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidInput = 6,
    InvalidState = 7,
    VersionConflict = 8,
    BadNonce = 9,
    Expired = 10,
    CapExceeded = 11,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportStatus {
    Requested = 1,
    Ready = 2,
    Acknowledged = 3,
    Revoked = 4,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Json = 1,
    Csv = 2,
    Pdf = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExportRecord {
    pub subject: Address,
    pub export_id: BytesN<32>,
    pub scope_hash: BytesN<32>,    // commitment to the categories/date range requested
    pub format: Format,
    pub request_hash: BytesN<32>,  // domain-separated hash of the signed request
    pub manifest_hash: BytesN<32>, // zero until Ready
    pub receipt_hash: BytesN<32>,  // zero until Acknowledged
    pub status: ExportStatus,
    pub version: u32,
    pub requested_at: u64,
    pub expires_at: u64,
    pub audit_head: BytesN<32>,    // hash chain head after the latest change
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Export(Address, BytesN<32>),
    Nonce(Address),
    Open(Address),
    AuditSeq(Address),
}

#[contract]
pub struct CareerDataExport;

#[contractimpl]
impl CareerDataExport {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    /// Admin manages the export operators (the off-chain export service accounts).
    pub fn set_operator(env: Env, admin: Address, operator: Address, active: bool) -> Result<(), Error> {
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin {
            return Err(Error::Unauthorized);
        }
        admin.require_auth();
        let key = DataKey::Operator(operator.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("op_set"),), (operator, active));
        Ok(())
    }

    /// Subject-authenticated export request.
    ///
    /// Idempotent: re-sending an identical request for an existing `export_id`
    /// returns the stored record without consuming a nonce. A *new* export needs
    /// the subject's next nonce and a bounded expiry, so a captured request cannot
    /// be replayed to open another export.
    pub fn request_export(
        env: Env,
        subject: Address,
        export_id: BytesN<32>,
        scope_hash: BytesN<32>,
        format: Format,
        nonce: u64,
        expires_at: u64,
    ) -> Result<ExportRecord, Error> {
        subject.require_auth();
        let key = DataKey::Export(subject.clone(), export_id.clone());
        let request_hash = request_hash(&env, &subject, &export_id, &scope_hash, format, nonce, expires_at);

        if let Some(existing) = env.storage().persistent().get::<_, ExportRecord>(&key) {
            if existing.request_hash == request_hash {
                env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
                return Ok(existing);
            }
            return Err(Error::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        if expires_at <= now {
            return Err(Error::Expired);
        }
        if expires_at > now.saturating_add(MAX_EXPORT_SECONDS) || scope_hash == zero(&env) {
            return Err(Error::InvalidInput);
        }
        let nonce_key = DataKey::Nonce(subject.clone());
        let expected: u64 = env.storage().persistent().get(&nonce_key).unwrap_or(0);
        if nonce != expected {
            return Err(Error::BadNonce);
        }
        let open_key = DataKey::Open(subject.clone());
        let open: u32 = env.storage().persistent().get(&open_key).unwrap_or(0);
        if open >= MAX_OPEN_EXPORTS {
            return Err(Error::CapExceeded);
        }
        env.storage().persistent().set(&nonce_key, &(expected + 1));
        env.storage().persistent().extend_ttl(&nonce_key, TTL_MIN, TTL_MAX);
        env.storage().persistent().set(&open_key, &(open + 1));
        env.storage().persistent().extend_ttl(&open_key, TTL_MIN, TTL_MAX);

        let mut rec = ExportRecord {
            subject: subject.clone(),
            export_id: export_id.clone(),
            scope_hash,
            format,
            request_hash: request_hash.clone(),
            manifest_hash: zero(&env),
            receipt_hash: zero(&env),
            status: ExportStatus::Requested,
            version: 1,
            requested_at: now,
            expires_at,
            audit_head: zero(&env),
        };
        rec.audit_head = append_audit(&env, &subject, &zero(&env), 1, &request_hash);
        save(&env, &key, &rec);
        env.events().publish((symbol_short!("exp_req"),), (subject, export_id, rec.audit_head.clone()));
        Ok(rec)
    }

    /// Operator marks the package ready, committing to its manifest hash.
    pub fn mark_ready(
        env: Env,
        operator: Address,
        subject: Address,
        export_id: BytesN<32>,
        manifest_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<ExportRecord, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Export(subject.clone(), export_id.clone());
        let mut rec: ExportRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        // Idempotent replay of the same transition.
        if rec.status == ExportStatus::Ready && rec.manifest_hash == manifest_hash && rec.version == expected_version.saturating_add(1) {
            return Ok(rec);
        }
        if rec.version != expected_version {
            return Err(Error::VersionConflict);
        }
        if rec.status != ExportStatus::Requested || manifest_hash == zero(&env) {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() >= rec.expires_at {
            return Err(Error::Expired);
        }
        rec.manifest_hash = manifest_hash.clone();
        rec.status = ExportStatus::Ready;
        rec.version += 1;
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &manifest_hash);
        save(&env, &key, &rec);
        env.events().publish((symbol_short!("exp_rdy"),), (subject, export_id, rec.audit_head.clone()));
        Ok(rec)
    }

    /// Subject confirms receipt (committing to a receipt hash) and closes the export.
    pub fn acknowledge(
        env: Env,
        subject: Address,
        export_id: BytesN<32>,
        receipt_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<ExportRecord, Error> {
        subject.require_auth();
        let key = DataKey::Export(subject.clone(), export_id.clone());
        let mut rec: ExportRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if rec.status == ExportStatus::Acknowledged && rec.receipt_hash == receipt_hash && rec.version == expected_version.saturating_add(1) {
            return Ok(rec);
        }
        if rec.version != expected_version {
            return Err(Error::VersionConflict);
        }
        if rec.status != ExportStatus::Ready || receipt_hash == zero(&env) {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() >= rec.expires_at {
            return Err(Error::Expired);
        }
        rec.receipt_hash = receipt_hash.clone();
        rec.status = ExportStatus::Acknowledged;
        rec.version += 1;
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &receipt_hash);
        save(&env, &key, &rec);
        release_open(&env, &subject);
        env.events().publish((symbol_short!("exp_ack"),), (subject, export_id, rec.audit_head.clone()));
        Ok(rec)
    }

    /// Subject withdraws a request/package before acknowledgement.
    pub fn revoke(env: Env, subject: Address, export_id: BytesN<32>) -> Result<ExportRecord, Error> {
        subject.require_auth();
        let key = DataKey::Export(subject.clone(), export_id.clone());
        let mut rec: ExportRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        match rec.status {
            ExportStatus::Revoked => return Ok(rec),
            ExportStatus::Acknowledged => return Err(Error::InvalidState),
            _ => {}
        }
        rec.status = ExportStatus::Revoked;
        rec.version += 1;
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &zero(&env));
        save(&env, &key, &rec);
        release_open(&env, &subject);
        env.events().publish((symbol_short!("exp_rev"),), (subject, export_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn get_export(env: Env, subject: Address, export_id: BytesN<32>) -> Option<ExportRecord> {
        env.storage().persistent().get(&DataKey::Export(subject, export_id))
    }

    pub fn next_nonce(env: Env, subject: Address) -> u64 {
        env.storage().persistent().get(&DataKey::Nonce(subject)).unwrap_or(0)
    }

    pub fn open_exports(env: Env, subject: Address) -> u32 {
        env.storage().persistent().get(&DataKey::Open(subject)).unwrap_or(0)
    }

    pub fn audit_count(env: Env, subject: Address) -> u32 {
        env.storage().persistent().get(&DataKey::AuditSeq(subject)).unwrap_or(0)
    }
}

fn zero(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[0u8; 32])
}

fn require_operator(env: &Env, operator: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) {
        return Err(Error::NotInitialized);
    }
    operator.require_auth();
    let ok: bool = env.storage().persistent().get(&DataKey::Operator(operator.clone())).unwrap_or(false);
    if !ok {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn save(env: &Env, key: &DataKey, rec: &ExportRecord) {
    env.storage().persistent().set(key, rec);
    env.storage().persistent().extend_ttl(key, TTL_MIN, TTL_MAX);
}

fn release_open(env: &Env, subject: &Address) {
    let key = DataKey::Open(subject.clone());
    let open: u32 = env.storage().persistent().get(&key).unwrap_or(0);
    env.storage().persistent().set(&key, &open.saturating_sub(1));
    env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
}

/// Domain-separated hash of the signed export request.
fn request_hash(
    env: &Env,
    subject: &Address,
    export_id: &BytesN<32>,
    scope_hash: &BytesN<32>,
    format: Format,
    nonce: u64,
    expires_at: u64,
) -> BytesN<32> {
    let mut p = Bytes::new(env);
    p.append(&Bytes::from_slice(env, DOMAIN));
    p.append(&env.current_contract_address().to_xdr(env));
    p.append(&Bytes::from_array(env, &env.ledger().network_id().to_array()));
    p.append(&subject.clone().to_xdr(env));
    p.append(&Bytes::from_array(env, &export_id.to_array()));
    p.append(&Bytes::from_array(env, &scope_hash.to_array()));
    p.append(&Bytes::from_array(env, &(format as u32).to_be_bytes()));
    p.append(&Bytes::from_array(env, &nonce.to_be_bytes()));
    p.append(&Bytes::from_array(env, &expires_at.to_be_bytes()));
    env.crypto().sha256(&p).into()
}

/// head' = sha256(domain || prev_head || seq || version || payload_hash). Returns the new head.
fn append_audit(env: &Env, subject: &Address, prev: &BytesN<32>, version: u32, payload: &BytesN<32>) -> BytesN<32> {
    let key = DataKey::AuditSeq(subject.clone());
    let seq: u32 = env.storage().persistent().get(&key).unwrap_or(0);
    env.storage().persistent().set(&key, &(seq.saturating_add(1)));
    env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
    let mut p = Bytes::new(env);
    p.append(&Bytes::from_slice(env, DOMAIN));
    p.append(&Bytes::from_array(env, &prev.to_array()));
    p.append(&Bytes::from_array(env, &seq.to_be_bytes()));
    p.append(&Bytes::from_array(env, &version.to_be_bytes()));
    p.append(&Bytes::from_array(env, &payload.to_array()));
    env.crypto().sha256(&p).into()
}
