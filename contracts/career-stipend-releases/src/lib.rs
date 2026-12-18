#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidAmount = 6,
    InvalidState = 7,
    VersionConflict = 8,
    RequestConflict = 9,
    Overflow = 10,
    TimeNotReached = 11,
    ChallengeWindowOpen = 12,
    ConditionMismatch = 13,
    NotAvailable = 14,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Role {
    FinanceAdmin = 1,
    Auditor = 2,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ReleaseState {
    Scheduled = 1,
    Released = 2,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StipendRelease {
    pub tenant_id: BytesN<32>,
    pub release_id: BytesN<32>,
    pub schedule_id: BytesN<32>,
    pub confirmation_id: BytesN<32>,
    pub installment_no: u32,
    pub amount: i128,
    pub release_at: u64,
    pub challenge_end: u64,
    pub condition_hash: BytesN<32>,
    pub state: ReleaseState,
    pub version: u32,
    pub created_at: u64,
    pub released_at: u64,
    pub last_actor: Address,
    pub last_reason_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduleReleaseRequest {
    pub release_id: BytesN<32>,
    pub schedule_id: BytesN<32>,
    pub confirmation_id: BytesN<32>,
    pub installment_no: u32,
    pub amount: i128,
    pub release_at: u64,
    pub challenge_end: u64,
    pub condition_hash: BytesN<32>,
    pub reason_hash: BytesN<32>,
    pub expected_version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestMarker {
    pub request_hash: BytesN<32>,
    pub result_version: u32,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Role(BytesN<32>, Address, Role),
    Release(BytesN<32>, BytesN<32>),
    Request(BytesN<32>, BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerStipendReleases;

#[contractimpl]
impl CareerStipendReleases {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn grant_role(env: Env, admin: Address, tenant_id: BytesN<32>, account: Address, role: Role) -> Result<(), ContractError> {
        Self::require_admin(&env, &admin)?;
        let key = DataKey::Role(tenant_id.clone(), account.clone(), role);
        env.storage().persistent().set(&key, &true);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("RL_ROLE"), tenant_id, role as u32), account);
        Ok(())
    }

    pub fn has_role(env: Env, tenant_id: BytesN<32>, account: Address, role: Role) -> bool {
        let key = DataKey::Role(tenant_id, account, role);
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if active { Self::extend(&env, &key); }
        active
    }

    pub fn schedule_release(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        request: ScheduleReleaseRequest,
    ) -> Result<StipendRelease, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::FinanceAdmin)?;
        if request.amount <= 0 || request.installment_no == 0 {
            return Err(ContractError::InvalidAmount);
        }
        if request.challenge_end < request.release_at {
            return Err(ContractError::InvalidState);
        }
        let req_hash = Self::schedule_hash(&env, &tenant_id, &request_id, &request);
        let req_key = DataKey::Request(tenant_id.clone(), request.release_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash { return Err(ContractError::RequestConflict); }
            let existing = Self::load(&env, &tenant_id, &request.release_id)?;
            Self::extend(&env, &req_key);
            return Ok(existing);
        }
        if request.expected_version != 0 { return Err(ContractError::VersionConflict); }
        let key = DataKey::Release(tenant_id.clone(), request.release_id.clone());
        if env.storage().persistent().has(&key) { return Err(ContractError::AlreadyExists); }
        let now = env.ledger().timestamp();
        let rec = StipendRelease {
            tenant_id: tenant_id.clone(),
            release_id: request.release_id.clone(),
            schedule_id: request.schedule_id,
            confirmation_id: request.confirmation_id,
            installment_no: request.installment_no,
            amount: request.amount,
            release_at: request.release_at,
            challenge_end: request.challenge_end,
            condition_hash: request.condition_hash,
            state: ReleaseState::Scheduled,
            version: 1,
            created_at: now,
            released_at: 0,
            last_actor: actor.clone(),
            last_reason_hash: request.reason_hash,
        };
        env.storage().persistent().set(&key, &rec);
        Self::extend(&env, &key);
        env.storage().persistent().set(&req_key, &RequestMarker { request_hash: req_hash, result_version: 1 });
        Self::extend(&env, &req_key);
        env.events().publish((symbol_short!("RL_SCH"), tenant_id, rec.release_id.clone()), (rec.version, ReleaseState::Scheduled as u32, actor));
        Ok(rec)
    }

    pub fn release_installment(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        release_id: BytesN<32>,
        request_id: BytesN<32>,
        condition_evidence_hash: BytesN<32>,
        confirmation_available: bool,
        reason_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<StipendRelease, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::FinanceAdmin)?;
        let mut rec = Self::load(&env, &tenant_id, &release_id)?;
        let req_hash = Self::release_hash(&env, &tenant_id, &release_id, &request_id, &condition_evidence_hash, confirmation_available, &reason_hash, expected_version);
        let req_key = DataKey::Request(tenant_id.clone(), release_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash { return Err(ContractError::RequestConflict); }
            Self::extend(&env, &req_key);
            return Ok(rec);
        }
        if rec.state != ReleaseState::Scheduled {
            return Err(ContractError::InvalidState);
        }
        if rec.version != expected_version {
            return Err(ContractError::VersionConflict);
        }
        if !confirmation_available {
            return Err(ContractError::NotAvailable);
        }
        let now = env.ledger().timestamp();
        if now < rec.release_at {
            return Err(ContractError::TimeNotReached);
        }
        if now < rec.challenge_end {
            return Err(ContractError::ChallengeWindowOpen);
        }
        if condition_evidence_hash != rec.condition_hash {
            return Err(ContractError::ConditionMismatch);
        }
        rec.state = ReleaseState::Released;
        rec.version = rec.version.checked_add(1).ok_or(ContractError::Overflow)?;
        rec.released_at = now;
        rec.last_actor = actor.clone();
        rec.last_reason_hash = reason_hash;
        let key = DataKey::Release(tenant_id.clone(), release_id.clone());
        env.storage().persistent().set(&key, &rec);
        Self::extend(&env, &key);
        env.storage().persistent().set(&req_key, &RequestMarker { request_hash: req_hash, result_version: rec.version });
        Self::extend(&env, &req_key);
        env.events().publish((symbol_short!("RL_REL"), tenant_id, release_id), (rec.version, actor));
        Ok(rec)
    }

    pub fn get_release(env: Env, tenant_id: BytesN<32>, release_id: BytesN<32>) -> Result<StipendRelease, ContractError> {
        Self::load(&env, &tenant_id, &release_id)
    }

    fn schedule_hash(env: &Env, tenant_id: &BytesN<32>, request_id: &BytesN<32>, request: &ScheduleReleaseRequest) -> BytesN<32> {
        let mut p = soroban_sdk::Bytes::new(env);
        p.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.release_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.schedule_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.confirmation_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.condition_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.reason_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.installment_no.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.amount.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.release_at.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.challenge_end.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.expected_version.to_be_bytes()));
        env.crypto().sha256(&p).into()
    }

    fn release_hash(
        env: &Env,
        tenant_id: &BytesN<32>,
        release_id: &BytesN<32>,
        request_id: &BytesN<32>,
        condition_evidence_hash: &BytesN<32>,
        confirmation_available: bool,
        reason_hash: &BytesN<32>,
        expected_version: u32,
    ) -> BytesN<32> {
        let mut p = soroban_sdk::Bytes::new(env);
        p.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &release_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &condition_evidence_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &reason_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &[if confirmation_available { 1u8 } else { 0u8 }]));
        p.append(&soroban_sdk::Bytes::from_array(env, &expected_version.to_be_bytes()));
        env.crypto().sha256(&p).into()
    }

    fn load(env: &Env, tenant_id: &BytesN<32>, release_id: &BytesN<32>) -> Result<StipendRelease, ContractError> {
        let key = DataKey::Release(tenant_id.clone(), release_id.clone());
        let v: StipendRelease = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        Self::extend(env, &key);
        Ok(v)
    }

    fn require_admin(env: &Env, admin: &Address) -> Result<(), ContractError> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::NotInitialized)?;
        if stored != *admin { return Err(ContractError::Unauthorized); }
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    fn require_role(env: &Env, actor: &Address, tenant_id: &BytesN<32>, role: Role) -> Result<(), ContractError> {
        actor.require_auth();
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if !active { return Err(ContractError::Unauthorized); }
        Self::extend(env, &key);
        Ok(())
    }

    fn extend(env: &Env, key: &DataKey) {
        env.storage().persistent().extend_ttl(key, RECORD_MIN_TTL, RECORD_MAX_TTL);
    }
}

mod tests;
