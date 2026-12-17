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
    InvalidExpiry = 7,
    InvalidState = 8,
    VersionConflict = 9,
    RequestConflict = 10,
    Overflow = 11,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Role {
    Employer = 1,
    FinanceAdmin = 2,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum IntentState {
    Pending = 1,
    Cancelled = 2,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FundingIntent {
    pub tenant_id: BytesN<32>,
    pub intent_id: BytesN<32>,
    pub schedule_id: BytesN<32>,
    pub placement_id: BytesN<32>,
    pub employer: Address,
    pub asset: BytesN<32>,
    pub amount: i128,
    pub release_conditions_hash: BytesN<32>,
    pub expires_at: u64,
    pub state: IntentState,
    pub version: u32,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_actor: Address,
    pub last_reason_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateFundingIntentRequest {
    pub intent_id: BytesN<32>,
    pub schedule_id: BytesN<32>,
    pub placement_id: BytesN<32>,
    pub asset: BytesN<32>,
    pub amount: i128,
    pub release_conditions_hash: BytesN<32>,
    pub expires_at: u64,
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
    Intent(BytesN<32>, BytesN<32>),
    Request(BytesN<32>, BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerStipendFundingIntents;

#[contractimpl]
impl CareerStipendFundingIntents {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn grant_role(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        account: Address,
        role: Role,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &admin)?;
        let key = DataKey::Role(tenant_id.clone(), account.clone(), role);
        env.storage().persistent().set(&key, &true);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("FI_ROLE"), tenant_id, role as u32), account);
        Ok(())
    }

    pub fn revoke_role(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        account: Address,
        role: Role,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &admin)?;
        let key = DataKey::Role(tenant_id.clone(), account.clone(), role);
        env.storage().persistent().set(&key, &false);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("FI_RVK"), tenant_id, role as u32), account);
        Ok(())
    }

    pub fn has_role(env: Env, tenant_id: BytesN<32>, account: Address, role: Role) -> bool {
        let key = DataKey::Role(tenant_id, account, role);
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if active {
            Self::extend(&env, &key);
        }
        active
    }

    pub fn create_funding_intent(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        request: CreateFundingIntentRequest,
    ) -> Result<FundingIntent, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::Employer)?;
        if request.amount <= 0 {
            return Err(ContractError::InvalidAmount);
        }
        if request.expires_at <= env.ledger().timestamp() {
            return Err(ContractError::InvalidExpiry);
        }
        let req_hash = Self::create_hash(&env, &tenant_id, &request_id, &request);
        let req_key = DataKey::Request(tenant_id.clone(), request.intent_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash {
                return Err(ContractError::RequestConflict);
            }
            let existing = Self::load_intent(&env, &tenant_id, &request.intent_id)?;
            Self::extend(&env, &req_key);
            return Ok(existing);
        }
        if request.expected_version != 0 {
            return Err(ContractError::VersionConflict);
        }
        let key = DataKey::Intent(tenant_id.clone(), request.intent_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        let intent = FundingIntent {
            tenant_id: tenant_id.clone(),
            intent_id: request.intent_id.clone(),
            schedule_id: request.schedule_id,
            placement_id: request.placement_id,
            employer: actor.clone(),
            asset: request.asset,
            amount: request.amount,
            release_conditions_hash: request.release_conditions_hash,
            expires_at: request.expires_at,
            state: IntentState::Pending,
            version: 1,
            created_at: now,
            updated_at: now,
            last_actor: actor.clone(),
            last_reason_hash: request.reason_hash,
        };
        env.storage().persistent().set(&key, &intent);
        Self::extend(&env, &key);
        env.storage().persistent().set(
            &req_key,
            &RequestMarker { request_hash: req_hash, result_version: 1 },
        );
        Self::extend(&env, &req_key);
        env.events().publish(
            (symbol_short!("FI_NEW"), tenant_id, intent.intent_id.clone()),
            (intent.version, IntentState::Pending as u32, actor),
        );
        Ok(intent)
    }

    pub fn cancel_intent(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        intent_id: BytesN<32>,
        request_id: BytesN<32>,
        reason_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<FundingIntent, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::Employer)?;
        let mut current = Self::load_intent(&env, &tenant_id, &intent_id)?;
        if current.employer != actor {
            // only creating employer or finance admin can cancel; employer checked above
        }
        if current.state != IntentState::Pending {
            return Err(ContractError::InvalidState);
        }
        if current.version != expected_version {
            return Err(ContractError::VersionConflict);
        }
        let req_hash = Self::cancel_hash(&env, &tenant_id, &intent_id, &request_id, &reason_hash, expected_version);
        let req_key = DataKey::Request(tenant_id.clone(), intent_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash {
                return Err(ContractError::RequestConflict);
            }
            Self::extend(&env, &req_key);
            return Ok(current);
        }
        current.state = IntentState::Cancelled;
        current.version = current.version.checked_add(1).ok_or(ContractError::Overflow)?;
        current.updated_at = env.ledger().timestamp();
        current.last_actor = actor.clone();
        current.last_reason_hash = reason_hash;
        let key = DataKey::Intent(tenant_id.clone(), intent_id.clone());
        env.storage().persistent().set(&key, &current);
        Self::extend(&env, &key);
        env.storage().persistent().set(&req_key, &RequestMarker { request_hash: req_hash, result_version: current.version });
        Self::extend(&env, &req_key);
        env.events().publish((symbol_short!("FI_CAN"), tenant_id, intent_id), (current.version, actor));
        Ok(current)
    }

    pub fn get_intent(
        env: Env,
        tenant_id: BytesN<32>,
        intent_id: BytesN<32>,
    ) -> Result<FundingIntent, ContractError> {
        Self::load_intent(&env, &tenant_id, &intent_id)
    }

    fn create_hash(
        env: &Env,
        tenant_id: &BytesN<32>,
        request_id: &BytesN<32>,
        request: &CreateFundingIntentRequest,
    ) -> BytesN<32> {
        let mut p = soroban_sdk::Bytes::new(env);
        p.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.intent_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.schedule_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.placement_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.asset.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.release_conditions_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.reason_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.amount.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.expires_at.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.expected_version.to_be_bytes()));
        env.crypto().sha256(&p).into()
    }

    fn cancel_hash(
        env: &Env,
        tenant_id: &BytesN<32>,
        intent_id: &BytesN<32>,
        request_id: &BytesN<32>,
        reason_hash: &BytesN<32>,
        expected_version: u32,
    ) -> BytesN<32> {
        let mut p = soroban_sdk::Bytes::new(env);
        p.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &intent_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &reason_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &expected_version.to_be_bytes()));
        env.crypto().sha256(&p).into()
    }

    fn load_intent(env: &Env, tenant_id: &BytesN<32>, intent_id: &BytesN<32>) -> Result<FundingIntent, ContractError> {
        let key = DataKey::Intent(tenant_id.clone(), intent_id.clone());
        let intent: FundingIntent = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        Self::extend(env, &key);
        Ok(intent)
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
