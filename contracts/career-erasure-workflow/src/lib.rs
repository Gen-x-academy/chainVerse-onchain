#![no_std]
//! CAREER-113: Career erasure workflow (authorization, commitment, audit).

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, xdr::ToXdr, Address, Bytes, BytesN, Env};

#[cfg(test)]
#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
const DOMAIN: &[u8] = b"chainverse.career.erasure.v1";
pub const MAX_OPEN_ERASURES: u32 = 5;
pub const MAX_ERASURE_SECONDS: u64 = 30 * 24 * 60 * 60;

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
    InvalidTransition = 8,
    VersionConflict = 9,
    BadNonce = 10,
    Expired = 11,
    CapExceeded = 12,
}

pub type ContractError = Error;
pub type ErasureError = Error;

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErasureStatus {
    Requested = 1,
    InProgress = 2,
    Completed = 3,
    PartiallyRetained = 4,
    Cancelled = 5,
    Failed = 6,
}

pub type ErasureState = ErasureStatus;
pub type Status = ErasureStatus;
pub type State = ErasureStatus;
pub type ErasureWorkflowStatus = ErasureStatus;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ErasureRecord {
    pub subject: Address,
    pub erasure_id: BytesN<32>,
    pub scope_hash: BytesN<32>,
    pub request_hash: BytesN<32>,
    pub status: ErasureStatus,
    pub version: u32,
    pub actor: Address,
    pub reason_hash: BytesN<32>,
    pub retention_reason_hash: BytesN<32>,
    pub system_hash: BytesN<32>,
    pub completed_systems: u32,
    pub requested_at: u64,
    pub updated_at: u64,
    pub expires_at: u64,
    pub audit_head: BytesN<32>,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Erasure(Address, BytesN<32>),
    Nonce(Address),
    Open(Address),
    AuditSeq(Address),
}

#[contract]
pub struct CareerErasureWorkflow;

#[contractimpl]
impl CareerErasureWorkflow {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> { Self::init(env, admin) }
    pub fn init(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) { return Err(Error::AlreadyInitialized); }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    pub fn set_operator(env: Env, admin: Address, operator: Address, active: bool) -> Result<(), Error> { Self::register_operator(env, admin, operator, active) }
    pub fn add_operator(env: Env, admin: Address, operator: Address, active: bool) -> Result<(), Error> { Self::register_operator(env, admin, operator, active) }
    pub fn grant_operator(env: Env, admin: Address, operator: Address, active: bool) -> Result<(), Error> { Self::register_operator(env, admin, operator, active) }
    pub fn register_operator(env: Env, admin: Address, operator: Address, active: bool) -> Result<(), Error> {
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin { return Err(Error::Unauthorized); }
        admin.require_auth();
        let key = DataKey::Operator(operator.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("op_set"),), (operator, active));
        Ok(())
    }

    pub fn request_erasure(env: Env, subject: Address, erasure_id: BytesN<32>, scope_hash: BytesN<32>, nonce: u64, expires_at: u64) -> Result<ErasureRecord, Error> {
        Self::submit_erasure(env, subject, erasure_id, scope_hash, nonce, expires_at)
    }
    pub fn request(env: Env, subject: Address, erasure_id: BytesN<32>, scope_hash: BytesN<32>, nonce: u64, expires_at: u64) -> Result<ErasureRecord, Error> {
        Self::submit_erasure(env, subject, erasure_id, scope_hash, nonce, expires_at)
    }
    pub fn open_erasure(env: Env, subject: Address, erasure_id: BytesN<32>, scope_hash: BytesN<32>, nonce: u64, expires_at: u64) -> Result<ErasureRecord, Error> {
        Self::submit_erasure(env, subject, erasure_id, scope_hash, nonce, expires_at)
    }
    pub fn create_erasure(env: Env, subject: Address, erasure_id: BytesN<32>, scope_hash: BytesN<32>, nonce: u64, expires_at: u64) -> Result<ErasureRecord, Error> {
        Self::submit_erasure(env, subject, erasure_id, scope_hash, nonce, expires_at)
    }
    pub fn submit_erasure(env: Env, subject: Address, erasure_id: BytesN<32>, scope_hash: BytesN<32>, nonce: u64, expires_at: u64) -> Result<ErasureRecord, Error> {
        subject.require_auth();
        let key = DataKey::Erasure(subject.clone(), erasure_id.clone());
        let request_hash = erasure_request_hash(&env, &subject, &erasure_id, &scope_hash, nonce, expires_at);
        if let Some(existing) = env.storage().persistent().get::<_, ErasureRecord>(&key) {
            if existing.request_hash == request_hash {
                env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
                return Ok(existing);
            }
            return Err(Error::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        if expires_at <= now { return Err(Error::Expired); }
        if expires_at > now.saturating_add(MAX_ERASURE_SECONDS) || scope_hash == zero(&env) { return Err(Error::InvalidInput); }
        let nonce_key = DataKey::Nonce(subject.clone());
        let expected: u64 = env.storage().persistent().get(&nonce_key).unwrap_or(0);
        if nonce != expected { return Err(Error::BadNonce); }
        let open_key = DataKey::Open(subject.clone());
        let open: u32 = env.storage().persistent().get(&open_key).unwrap_or(0);
        if open >= MAX_OPEN_ERASURES { return Err(Error::CapExceeded); }
        env.storage().persistent().set(&nonce_key, &(expected + 1));
        env.storage().persistent().extend_ttl(&nonce_key, TTL_MIN, TTL_MAX);
        env.storage().persistent().set(&open_key, &(open + 1));
        env.storage().persistent().extend_ttl(&open_key, TTL_MIN, TTL_MAX);

        let mut rec = ErasureRecord {
            subject: subject.clone(),
            erasure_id: erasure_id.clone(),
            scope_hash,
            request_hash: request_hash.clone(),
            status: ErasureStatus::Requested,
            version: 1,
            actor: subject.clone(),
            reason_hash: zero(&env),
            retention_reason_hash: zero(&env),
            system_hash: zero(&env),
            completed_systems: 0,
            requested_at: now,
            updated_at: now,
            expires_at,
            audit_head: zero(&env),
        };
        rec.audit_head = append_audit(&env, &subject, &zero(&env), 1, &request_hash);
        save(&env, &key, &rec);
        env.events().publish((symbol_short!("ers_req"),), (subject, erasure_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn mark_in_progress(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_started(env, operator, subject, erasure_id, expected_version) }
    pub fn begin(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_started(env, operator, subject, erasure_id, expected_version) }
    pub fn start(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_started(env, operator, subject, erasure_id, expected_version) }
    pub fn mark_processing(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_started(env, operator, subject, erasure_id, expected_version) }
    pub fn progress(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_started(env, operator, subject, erasure_id, expected_version) }
    pub fn mark_started(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Erasure(subject.clone(), erasure_id.clone());
        let mut rec: ErasureRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if rec.status == ErasureStatus::InProgress && rec.version == expected_version.saturating_add(1) { return Ok(rec); }
        if rec.version != expected_version { return Err(Error::VersionConflict); }
        if rec.status != ErasureStatus::Requested { return Err(Error::InvalidState); }
        if env.ledger().timestamp() >= rec.expires_at { return Err(Error::Expired); }
        rec.status = ErasureStatus::InProgress;
        rec.actor = operator.clone();
        rec.version += 1;
        rec.updated_at = env.ledger().timestamp();
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &zero(&env));
        save(&env, &key, &rec);
        env.events().publish((symbol_short!("ers_prg"),), (subject, erasure_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn attest(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::record_attestation(env, operator, subject, erasure_id, system_hash, expected_version) }
    pub fn attest_system(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::record_attestation(env, operator, subject, erasure_id, system_hash, expected_version) }
    pub fn report_system(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::record_attestation(env, operator, subject, erasure_id, system_hash, expected_version) }
    pub fn system_done(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::record_attestation(env, operator, subject, erasure_id, system_hash, expected_version) }
    pub fn complete_system(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::record_attestation(env, operator, subject, erasure_id, system_hash, expected_version) }
    pub fn mark_system_complete(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::record_attestation(env, operator, subject, erasure_id, system_hash, expected_version) }
    pub fn record_attestation(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, system_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> {
        require_operator(&env, &operator)?;
        if system_hash == zero(&env) { return Err(Error::InvalidInput); }
        let key = DataKey::Erasure(subject.clone(), erasure_id.clone());
        let mut rec: ErasureRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if rec.status == ErasureStatus::InProgress && rec.system_hash == system_hash && rec.version == expected_version.saturating_add(1) { return Ok(rec); }
        if rec.version != expected_version { return Err(Error::VersionConflict); }
        if rec.status != ErasureStatus::InProgress { return Err(Error::InvalidState); }
        if env.ledger().timestamp() >= rec.expires_at { return Err(Error::Expired); }
        rec.system_hash = system_hash.clone();
        rec.completed_systems = rec.completed_systems.saturating_add(1);
        rec.actor = operator.clone();
        rec.version += 1;
        rec.updated_at = env.ledger().timestamp();
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &system_hash);
        save(&env, &key, &rec);
        env.events().publish((symbol_short!("ers_att"),), (subject, erasure_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn complete(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_completed(env, operator, subject, erasure_id, expected_version) }
    pub fn finalize(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_completed(env, operator, subject, erasure_id, expected_version) }
    pub fn close(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_completed(env, operator, subject, erasure_id, expected_version) }
    pub fn complete_erasure(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_completed(env, operator, subject, erasure_id, expected_version) }
    pub fn finish(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_completed(env, operator, subject, erasure_id, expected_version) }
    pub fn mark_complete(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::mark_completed(env, operator, subject, erasure_id, expected_version) }
    pub fn mark_completed(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Erasure(subject.clone(), erasure_id.clone());
        let mut rec: ErasureRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if rec.status == ErasureStatus::Completed && rec.version == expected_version.saturating_add(1) { return Ok(rec); }
        if rec.version != expected_version { return Err(Error::VersionConflict); }
        if rec.status != ErasureStatus::InProgress { return Err(Error::InvalidState); }
        if env.ledger().timestamp() >= rec.expires_at { return Err(Error::Expired); }
        rec.status = ErasureStatus::Completed;
        rec.actor = operator.clone();
        rec.version += 1;
        rec.updated_at = env.ledger().timestamp();
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &zero(&env));
        save(&env, &key, &rec);
        release_open(&env, &subject);
        env.events().publish((symbol_short!("ers_done"),), (subject, erasure_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn retain(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, reason_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::retain_with_reason(env, operator, subject, erasure_id, reason_hash, expected_version) }
    pub fn partially_retain(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, reason_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::retain_with_reason(env, operator, subject, erasure_id, reason_hash, expected_version) }
    pub fn retain_lawful(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, reason_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::retain_with_reason(env, operator, subject, erasure_id, reason_hash, expected_version) }
    pub fn mark_retained(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, reason_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::retain_with_reason(env, operator, subject, erasure_id, reason_hash, expected_version) }
    pub fn retain_records(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, reason_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> { Self::retain_with_reason(env, operator, subject, erasure_id, reason_hash, expected_version) }
    pub fn retain_with_reason(env: Env, operator: Address, subject: Address, erasure_id: BytesN<32>, reason_hash: BytesN<32>, expected_version: u32) -> Result<ErasureRecord, Error> {
        require_operator(&env, &operator)?;
        if reason_hash == zero(&env) { return Err(Error::InvalidInput); }
        let key = DataKey::Erasure(subject.clone(), erasure_id.clone());
        let mut rec: ErasureRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if rec.status == ErasureStatus::PartiallyRetained && rec.retention_reason_hash == reason_hash && rec.version == expected_version.saturating_add(1) { return Ok(rec); }
        if rec.version != expected_version { return Err(Error::VersionConflict); }
        if rec.status != ErasureStatus::Requested && rec.status != ErasureStatus::InProgress { return Err(Error::InvalidState); }
        if env.ledger().timestamp() >= rec.expires_at { return Err(Error::Expired); }
        rec.status = ErasureStatus::PartiallyRetained;
        rec.actor = operator.clone();
        rec.reason_hash = reason_hash.clone();
        rec.retention_reason_hash = reason_hash.clone();
        rec.version += 1;
        rec.updated_at = env.ledger().timestamp();
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &reason_hash);
        save(&env, &key, &rec);
        release_open(&env, &subject);
        env.events().publish((symbol_short!("ers_ret"),), (subject, erasure_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn cancel(env: Env, subject: Address, erasure_id: BytesN<32>) -> Result<ErasureRecord, Error> { Self::cancel_erasure(env, subject, erasure_id) }
    pub fn revoke(env: Env, subject: Address, erasure_id: BytesN<32>) -> Result<ErasureRecord, Error> { Self::cancel_erasure(env, subject, erasure_id) }
    pub fn abort(env: Env, subject: Address, erasure_id: BytesN<32>) -> Result<ErasureRecord, Error> { Self::cancel_erasure(env, subject, erasure_id) }
    pub fn withdraw(env: Env, subject: Address, erasure_id: BytesN<32>) -> Result<ErasureRecord, Error> { Self::cancel_erasure(env, subject, erasure_id) }
    pub fn cancel_erasure(env: Env, subject: Address, erasure_id: BytesN<32>) -> Result<ErasureRecord, Error> {
        subject.require_auth();
        let key = DataKey::Erasure(subject.clone(), erasure_id.clone());
        let mut rec: ErasureRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        match rec.status {
            ErasureStatus::Cancelled => return Ok(rec),
            ErasureStatus::Completed | ErasureStatus::PartiallyRetained => return Err(Error::InvalidState),
            _ => {}
        }
        rec.status = ErasureStatus::Cancelled;
        rec.actor = subject.clone();
        rec.version += 1;
        rec.updated_at = env.ledger().timestamp();
        rec.audit_head = append_audit(&env, &subject, &rec.audit_head, rec.version, &zero(&env));
        save(&env, &key, &rec);
        release_open(&env, &subject);
        env.events().publish((symbol_short!("ers_can"),), (subject, erasure_id, rec.audit_head.clone()));
        Ok(rec)
    }

    pub fn get_erasure(env: Env, subject: Address, erasure_id: BytesN<32>) -> Option<ErasureRecord> { Self::get(env, subject, erasure_id) }
    pub fn get(env: Env, subject: Address, erasure_id: BytesN<32>) -> Option<ErasureRecord> { Self::get_request(env, subject, erasure_id) }
    pub fn get_request(env: Env, subject: Address, erasure_id: BytesN<32>) -> Option<ErasureRecord> { Self::get_status_record(env, subject, erasure_id) }
    pub fn get_status_record(env: Env, subject: Address, erasure_id: BytesN<32>) -> Option<ErasureRecord> {
        env.storage().persistent().get(&DataKey::Erasure(subject, erasure_id))
    }
    pub fn get_status(env: Env, subject: Address, erasure_id: BytesN<32>) -> Option<ErasureStatus> {
        env.storage().persistent().get::<_, ErasureRecord>(&DataKey::Erasure(subject, erasure_id)).map(|r| r.status)
    }
    pub fn status(env: Env, subject: Address, erasure_id: BytesN<32>) -> Option<ErasureStatus> { Self::get_status(env, subject, erasure_id) }

    pub fn next_nonce(env: Env, subject: Address) -> u64 {
        env.storage().persistent().get(&DataKey::Nonce(subject)).unwrap_or(0)
    }

    pub fn open_erasures(env: Env, subject: Address) -> u32 { Self::open_count(env, subject) }
    pub fn open_requests(env: Env, subject: Address) -> u32 { Self::open_count(env, subject) }
    pub fn open_count(env: Env, subject: Address) -> u32 {
        env.storage().persistent().get(&DataKey::Open(subject)).unwrap_or(0)
    }

    pub fn audit_count(env: Env, subject: Address) -> u32 {
        env.storage().persistent().get(&DataKey::AuditSeq(subject)).unwrap_or(0)
    }

    pub fn version(_env: Env) -> u32 { 1 }
}

fn zero(env: &Env) -> BytesN<32> { BytesN::from_array(env, &[0u8; 32]) }

fn require_operator(env: &Env, operator: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) { return Err(Error::NotInitialized); }
    operator.require_auth();
    let ok: bool = env.storage().persistent().get(&DataKey::Operator(operator.clone())).unwrap_or(false);
    if !ok { return Err(Error::Unauthorized); }
    Ok(())
}

fn save(env: &Env, key: &DataKey, rec: &ErasureRecord) {
    env.storage().persistent().set(key, rec);
    env.storage().persistent().extend_ttl(key, TTL_MIN, TTL_MAX);
}

fn release_open(env: &Env, subject: &Address) {
    let key = DataKey::Open(subject.clone());
    let open: u32 = env.storage().persistent().get(&key).unwrap_or(0);
    env.storage().persistent().set(&key, &open.saturating_sub(1));
    env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
}

fn erasure_request_hash(env: &Env, subject: &Address, erasure_id: &BytesN<32>, scope_hash: &BytesN<32>, nonce: u64, expires_at: u64) -> BytesN<32> {
    let mut p = Bytes::new(env);
    p.append(&Bytes::from_slice(env, DOMAIN));
    p.append(&env.current_contract_address().to_xdr(env));
    p.append(&Bytes::from_array(env, &env.ledger().network_id().to_array()));
    p.append(&subject.clone().to_xdr(env));
    p.append(&Bytes::from_array(env, &erasure_id.to_array()));
    p.append(&Bytes::from_array(env, &scope_hash.to_array()));
    p.append(&Bytes::from_array(env, &nonce.to_be_bytes()));
    p.append(&Bytes::from_array(env, &expires_at.to_be_bytes()));
    env.crypto().sha256(&p).into()
}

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
