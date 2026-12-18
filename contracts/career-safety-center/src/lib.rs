#![no_std]
//! CAREER-101: Privacy-minimized on-chain safety center primitive.
//! Stores case status/commitments and block choices only; no private reports or PII.

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env};

#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
const MAX_CASES: u32 = 20_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidState = 6,
    VersionConflict = 7,
    CapExceeded = 8,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaseCategory {
    Scam = 1,
    Privacy = 2,
    Abuse = 3,
    Emergency = 4,
    Other = 5,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaseStatus {
    Open = 1,
    UnderReview = 2,
    Escalated = 3,
    Resolved = 4,
    Closed = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SafetyCase {
    pub tenant_id: BytesN<32>,
    pub case_id: BytesN<32>,
    pub reporter: Address,
    pub category: CaseCategory,
    pub evidence_hash: BytesN<32>, // commitment to off-chain report/evidence
    pub privacy_hash: BytesN<32>,  // commitment to reporter privacy choices
    pub action_hash: BytesN<32>,   // latest trusted-support action/guidance commitment
    pub status: CaseStatus,
    pub version: u32,
    pub updated_by: Address,
    pub created_at: u64,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Case(BytesN<32>, BytesN<32>),
    Block(Address, BytesN<32>, BytesN<32>), // reporter, tenant, subject_hash
    Count(BytesN<32>),
}

#[contract]
pub struct CareerSafetyCenter;

#[contractimpl]
impl CareerSafetyCenter {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) { return Err(Error::AlreadyInitialized); }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    pub fn set_operator(env: Env, admin: Address, account: Address, active: bool) -> Result<(), Error> {
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin { return Err(Error::Unauthorized); }
        admin.require_auth();
        let key = DataKey::Operator(account.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("op_set"),), (account, active));
        Ok(())
    }

    /// Submit a safety case commitment. Reporter-controlled; no private payload on-chain.
    pub fn submit_case(
        env: Env,
        reporter: Address,
        tenant_id: BytesN<32>,
        case_id: BytesN<32>,
        category: CaseCategory,
        evidence_hash: BytesN<32>,
        privacy_hash: BytesN<32>,
    ) -> Result<SafetyCase, Error> {
        reporter.require_auth();
        let key = DataKey::Case(tenant_id.clone(), case_id.clone());
        if let Some(existing) = env.storage().persistent().get::<_, SafetyCase>(&key) {
            if existing.reporter == reporter && existing.category == category
                && existing.evidence_hash == evidence_hash && existing.privacy_hash == privacy_hash {
                env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
                return Ok(existing);
            }
            return Err(Error::AlreadyExists);
        }
        let count_key = DataKey::Count(tenant_id.clone());
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        if count >= MAX_CASES { return Err(Error::CapExceeded); }
        let now = env.ledger().timestamp();
        let case = SafetyCase {
            tenant_id: tenant_id.clone(),
            case_id: case_id.clone(),
            reporter: reporter.clone(),
            category,
            evidence_hash,
            privacy_hash,
            action_hash: BytesN::from_array(&env, &[0u8; 32]),
            status: CaseStatus::Open,
            version: 1,
            updated_by: reporter,
            created_at: now,
            updated_at: now,
        };
        env.storage().persistent().set(&key, &case);
        env.storage().persistent().set(&count_key, &(count + 1));
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.storage().persistent().extend_ttl(&count_key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("case_new"),), (tenant_id, case_id, category));
        Ok(case)
    }

    /// Trusted-support/operator case status update. Versioned and transition-checked.
    pub fn update_case(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        case_id: BytesN<32>,
        status: CaseStatus,
        action_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<SafetyCase, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Case(tenant_id.clone(), case_id.clone());
        let mut case: SafetyCase = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if case.version != expected_version { return Err(Error::VersionConflict); }
        if !valid_transition(case.status, status) { return Err(Error::InvalidState); }
        if case.status == status && case.action_hash == action_hash && case.updated_by == operator {
            env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
            return Ok(case);
        }
        case.status = status;
        case.action_hash = action_hash;
        case.updated_by = operator;
        case.updated_at = env.ledger().timestamp();
        case.version = case.version.checked_add(1).ok_or(Error::CapExceeded)?;
        env.storage().persistent().set(&key, &case);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("case_upd"),), (tenant_id, case_id, status, case.version));
        Ok(case)
    }

    /// Reporter privacy/block choice. subject_hash is a commitment (no raw identity).
    pub fn set_block(
        env: Env,
        reporter: Address,
        tenant_id: BytesN<32>,
        subject_hash: BytesN<32>,
        blocked: bool,
    ) -> Result<(), Error> {
        reporter.require_auth();
        let key = DataKey::Block(reporter.clone(), tenant_id.clone(), subject_hash.clone());
        env.storage().persistent().set(&key, &blocked);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("blocked"),), (reporter, tenant_id, subject_hash, blocked));
        Ok(())
    }

    pub fn get_case(env: Env, tenant_id: BytesN<32>, case_id: BytesN<32>) -> Option<SafetyCase> {
        env.storage().persistent().get(&DataKey::Case(tenant_id, case_id))
    }

    pub fn is_blocked(env: Env, reporter: Address, tenant_id: BytesN<32>, subject_hash: BytesN<32>) -> bool {
        env.storage().persistent().get(&DataKey::Block(reporter, tenant_id, subject_hash)).unwrap_or(false)
    }
}

fn require_operator(env: &Env, account: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) { return Err(Error::NotInitialized); }
    account.require_auth();
    let active: bool = env.storage().persistent().get(&DataKey::Operator(account.clone())).unwrap_or(false);
    if !active { return Err(Error::Unauthorized); }
    Ok(())
}

fn valid_transition(from: CaseStatus, to: CaseStatus) -> bool {
    matches!(
        (from, to),
        (CaseStatus::Open, CaseStatus::UnderReview)
            | (CaseStatus::Open, CaseStatus::Escalated)
            | (CaseStatus::Open, CaseStatus::Closed)
            | (CaseStatus::UnderReview, CaseStatus::Escalated)
            | (CaseStatus::UnderReview, CaseStatus::Resolved)
            | (CaseStatus::UnderReview, CaseStatus::Closed)
            | (CaseStatus::Escalated, CaseStatus::UnderReview)
            | (CaseStatus::Escalated, CaseStatus::Resolved)
            | (CaseStatus::Escalated, CaseStatus::Closed)
            | (CaseStatus::Resolved, CaseStatus::Closed)
    )
}
