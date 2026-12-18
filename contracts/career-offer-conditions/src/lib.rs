#![no_std]
// CAREER-087: Manage conditional offer requirements.
// Privacy-minimized: condition metadata + consent/due/status + restricted evidence hash only.
// No private evidence, documents, or candidate PII on-chain.
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    InvalidState = 5,
    VersionConflict = 6,
    RequestConflict = 7,
    InvalidInput = 8,
    Expired = 9,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role { Admin = 0, Hiring = 1, Compliance = 2, Candidate = 3 }

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConditionKind { Background = 1, Credential = 2, Eligibility = 3, Reference = 4, Document = 5 }

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConditionStatus { PendingConsent = 1, Active = 2, InReview = 3, Satisfied = 4, Waived = 5, Failed = 6, Expired = 7 }

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Condition {
    pub tenant_id: BytesN<32>,
    pub offer_id: BytesN<32>,
    pub condition_id: BytesN<32>,
    pub kind: ConditionKind,
    pub status: ConditionStatus,
    pub due_at: u64,
    pub consent_hash: BytesN<32>,   // hash of off-chain consent record; no private content
    pub evidence_hash: BytesN<32>,  // restricted evidence reference hash only
    pub reason_hash: BytesN<32>,
    pub version: u32,
    pub created_by: Address,
    pub updated_by: Address,
    pub created_at: u64,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestMarker { pub base_version: u32, pub target_version: u32, pub request_hash: BytesN<32> }

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Role(BytesN<32>, Address, Role),
    Condition(BytesN<32>, BytesN<32>, BytesN<32>),
    Request(BytesN<32>, BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerOfferConditionsContract;

#[contractimpl]
impl CareerOfferConditionsContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) { return Err(ContractError::AlreadyInitialized); }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn grant_role(env: Env, admin: Address, tenant_id: BytesN<32>, actor: Address, role: Role) -> Result<(), ContractError> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::NotInitialized)?;
        if stored != admin { return Err(ContractError::Unauthorized); }
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        env.storage().persistent().set(&key, &true);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("role"), symbol_short!("grant")), (tenant_id, actor, role as u32));
        Ok(())
    }

    /// Create a conditional requirement. Starts in PendingConsent until candidate consent is recorded.
    pub fn create_condition(
        env: Env, actor: Address, tenant_id: BytesN<32>, offer_id: BytesN<32>, condition_id: BytesN<32>,
        kind: ConditionKind, due_at: u64, reason_hash: BytesN<32>, request_id: BytesN<32>, request_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        Self::require_role(&env, &tenant_id, &actor, Role::Hiring)?;
        if due_at == 0 { return Err(ContractError::InvalidInput); }
        let key = DataKey::Condition(tenant_id.clone(), offer_id.clone(), condition_id.clone());
        let req_key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(m) = env.storage().persistent().get::<_, RequestMarker>(&req_key) {
            if m.base_version == 0 && m.target_version == 1 && m.request_hash == request_hash { return Ok(()); }
            return Err(ContractError::RequestConflict);
        }
        if env.storage().persistent().has(&key) { return Err(ContractError::InvalidState); }
        let now = env.ledger().timestamp();
        let c = Condition {
            tenant_id: tenant_id.clone(), offer_id: offer_id.clone(), condition_id: condition_id.clone(),
            kind, status: ConditionStatus::PendingConsent, due_at,
            consent_hash: BytesN::from_array(&env, &[0u8;32]),
            evidence_hash: BytesN::from_array(&env, &[0u8;32]),
            reason_hash, version: 1, created_by: actor.clone(), updated_by: actor.clone(),
            created_at: now, updated_at: now,
        };
        env.storage().persistent().set(&key, &c);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Self::commit(&env, &req_key, 0, 1, &request_hash);
        env.events().publish((symbol_short!("cond"), symbol_short!("create")), (tenant_id, offer_id, condition_id, kind as u32, due_at));
        Ok(())
    }

    /// Candidate records consent (hash of off-chain consent record). Moves PendingConsent -> Active.
    pub fn record_consent(
        env: Env, actor: Address, tenant_id: BytesN<32>, offer_id: BytesN<32>, condition_id: BytesN<32>,
        consent_hash: BytesN<32>, request_id: BytesN<32>, request_hash: BytesN<32>, expected_version: u32,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        Self::require_role(&env, &tenant_id, &actor, Role::Candidate)?;
        let key = DataKey::Condition(tenant_id.clone(), offer_id.clone(), condition_id.clone());
        let mut c: Condition = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        let req_key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(m) = env.storage().persistent().get::<_, RequestMarker>(&req_key) {
            if m.base_version == expected_version && m.request_hash == request_hash { return Ok(()); }
            return Err(ContractError::RequestConflict);
        }
        if c.version != expected_version { return Err(ContractError::VersionConflict); }
        if c.status != ConditionStatus::PendingConsent { return Err(ContractError::InvalidState); }
        c.status = ConditionStatus::Active;
        c.consent_hash = consent_hash;
        c.version += 1; c.updated_by = actor.clone(); c.updated_at = env.ledger().timestamp();
        env.storage().persistent().set(&key, &c);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Self::commit(&env, &req_key, expected_version, c.version, &request_hash);
        env.events().publish((symbol_short!("cond"), symbol_short!("consent")), (tenant_id, offer_id, condition_id, c.version, actor));
        Ok(())
    }

    /// Compliance/Hiring updates status with restricted evidence hash. Enforces lifecycle.
    pub fn update_status(
        env: Env, actor: Address, tenant_id: BytesN<32>, offer_id: BytesN<32>, condition_id: BytesN<32>,
        new_status: ConditionStatus, evidence_hash: BytesN<32>, reason_hash: BytesN<32>,
        request_id: BytesN<32>, request_hash: BytesN<32>, expected_version: u32,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        let is_compliance = Self::has_role(&env, &tenant_id, &actor, Role::Compliance);
        let is_hiring = Self::has_role(&env, &tenant_id, &actor, Role::Hiring);
        if !is_compliance && !is_hiring { return Err(ContractError::Unauthorized); }
        let key = DataKey::Condition(tenant_id.clone(), offer_id.clone(), condition_id.clone());
        let mut c: Condition = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        let req_key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(m) = env.storage().persistent().get::<_, RequestMarker>(&req_key) {
            if m.base_version == expected_version && m.request_hash == request_hash { return Ok(()); }
            return Err(ContractError::RequestConflict);
        }
        if c.version != expected_version { return Err(ContractError::VersionConflict); }
        if !Self::valid_transition(c.status, new_status) { return Err(ContractError::InvalidState); }
        let now = env.ledger().timestamp();
        if c.due_at != 0 && now > c.due_at && new_status == ConditionStatus::Satisfied {
            return Err(ContractError::Expired);
        }
        c.status = new_status;
        c.evidence_hash = evidence_hash;
        c.reason_hash = reason_hash;
        c.version += 1; c.updated_by = actor.clone(); c.updated_at = now;
        env.storage().persistent().set(&key, &c);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Self::commit(&env, &req_key, expected_version, c.version, &request_hash);
        env.events().publish((symbol_short!("cond"), symbol_short!("status")), (tenant_id, offer_id, condition_id, new_status as u32, c.version, actor));
        Ok(())
    }

    pub fn get_condition(env: Env, tenant_id: BytesN<32>, offer_id: BytesN<32>, condition_id: BytesN<32>) -> Result<Condition, ContractError> {
        env.storage().persistent().get(&DataKey::Condition(tenant_id, offer_id, condition_id)).ok_or(ContractError::NotFound)
    }

    fn valid_transition(from: ConditionStatus, to: ConditionStatus) -> bool {
        matches!((from, to),
            (ConditionStatus::Active, ConditionStatus::InReview)
            | (ConditionStatus::Active, ConditionStatus::Satisfied)
            | (ConditionStatus::Active, ConditionStatus::Failed)
            | (ConditionStatus::Active, ConditionStatus::Waived)
            | (ConditionStatus::Active, ConditionStatus::Expired)
            | (ConditionStatus::InReview, ConditionStatus::Satisfied)
            | (ConditionStatus::InReview, ConditionStatus::Failed)
            | (ConditionStatus::InReview, ConditionStatus::Waived)
            | (ConditionStatus::InReview, ConditionStatus::Expired)
            | (ConditionStatus::PendingConsent, ConditionStatus::Waived)
            | (ConditionStatus::PendingConsent, ConditionStatus::Expired)
        )
    }

    fn has_role(env: &Env, tenant_id: &BytesN<32>, actor: &Address, role: Role) -> bool {
        env.storage().persistent().get(&DataKey::Role(tenant_id.clone(), actor.clone(), role)).unwrap_or(false)
    }
    fn require_role(env: &Env, tenant_id: &BytesN<32>, actor: &Address, role: Role) -> Result<(), ContractError> {
        if !Self::has_role(env, tenant_id, actor, role) { return Err(ContractError::Unauthorized); }
        Ok(())
    }
    fn commit(env: &Env, req_key: &DataKey, base: u32, target: u32, hash: &BytesN<32>) {
        let marker = RequestMarker { base_version: base, target_version: target, request_hash: hash.clone() };
        env.storage().persistent().set(req_key, &marker);
        env.storage().persistent().extend_ttl(req_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
    }
}

#[cfg(test)]
mod tests;
