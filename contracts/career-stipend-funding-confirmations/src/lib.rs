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
    AssetMismatch = 11,
    DestinationMismatch = 12,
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
pub enum FundingState {
    Available = 1,
    Underpaid = 2,
    Overpaid = 3,
    Rejected = 4,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FundingConfirmation {
    pub tenant_id: BytesN<32>,
    pub confirmation_id: BytesN<32>,
    pub intent_id: BytesN<32>,
    pub placement_id: BytesN<32>,
    pub asset: BytesN<32>,
    pub destination_commitment: BytesN<32>,
    pub expected_amount: i128,
    pub confirmed_amount: i128,
    pub finality_ref_hash: BytesN<32>,
    pub state: FundingState,
    pub version: u32,
    pub confirmed_at: u64,
    pub actor: Address,
    pub reason_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfirmFundingRequest {
    pub confirmation_id: BytesN<32>,
    pub intent_id: BytesN<32>,
    pub placement_id: BytesN<32>,
    pub asset: BytesN<32>,
    pub destination_commitment: BytesN<32>,
    pub expected_amount: i128,
    pub confirmed_amount: i128,
    pub finality_ref_hash: BytesN<32>,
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
    Confirmation(BytesN<32>, BytesN<32>),
    Request(BytesN<32>, BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerStipendFundingConfirmations;

#[contractimpl]
impl CareerStipendFundingConfirmations {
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
        env.events().publish((symbol_short!("FC_ROLE"), tenant_id, role as u32), account);
        Ok(())
    }

    pub fn revoke_role(env: Env, admin: Address, tenant_id: BytesN<32>, account: Address, role: Role) -> Result<(), ContractError> {
        Self::require_admin(&env, &admin)?;
        let key = DataKey::Role(tenant_id.clone(), account.clone(), role);
        env.storage().persistent().set(&key, &false);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("FC_RVK"), tenant_id, role as u32), account);
        Ok(())
    }

    pub fn has_role(env: Env, tenant_id: BytesN<32>, account: Address, role: Role) -> bool {
        let key = DataKey::Role(tenant_id, account, role);
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if active { Self::extend(&env, &key); }
        active
    }

    pub fn confirm_funding(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        request: ConfirmFundingRequest,
    ) -> Result<FundingConfirmation, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::FinanceAdmin)?;
        if request.expected_amount <= 0 || request.confirmed_amount < 0 {
            return Err(ContractError::InvalidAmount);
        }
        let req_hash = Self::req_hash(&env, &tenant_id, &request_id, &request);
        let req_key = DataKey::Request(tenant_id.clone(), request.confirmation_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash {
                return Err(ContractError::RequestConflict);
            }
            let existing = Self::load(&env, &tenant_id, &request.confirmation_id)?;
            Self::extend(&env, &req_key);
            return Ok(existing);
        }
        if request.expected_version != 0 {
            return Err(ContractError::VersionConflict);
        }
        let key = DataKey::Confirmation(tenant_id.clone(), request.confirmation_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }

        let state = if request.confirmed_amount == 0 {
            FundingState::Rejected
        } else if request.confirmed_amount == request.expected_amount {
            FundingState::Available
        } else if request.confirmed_amount < request.expected_amount {
            FundingState::Underpaid
        } else {
            FundingState::Overpaid
        };

        let confirmation = FundingConfirmation {
            tenant_id: tenant_id.clone(),
            confirmation_id: request.confirmation_id.clone(),
            intent_id: request.intent_id,
            placement_id: request.placement_id,
            asset: request.asset,
            destination_commitment: request.destination_commitment,
            expected_amount: request.expected_amount,
            confirmed_amount: request.confirmed_amount,
            finality_ref_hash: request.finality_ref_hash,
            state,
            version: 1,
            confirmed_at: env.ledger().timestamp(),
            actor: actor.clone(),
            reason_hash: request.reason_hash,
        };
        env.storage().persistent().set(&key, &confirmation);
        Self::extend(&env, &key);
        env.storage().persistent().set(&req_key, &RequestMarker { request_hash: req_hash, result_version: 1 });
        Self::extend(&env, &req_key);
        env.events().publish(
            (symbol_short!("FC_OK"), tenant_id, confirmation.confirmation_id.clone()),
            (confirmation.version, state as u32, actor),
        );
        Ok(confirmation)
    }

    pub fn get_confirmation(env: Env, tenant_id: BytesN<32>, confirmation_id: BytesN<32>) -> Result<FundingConfirmation, ContractError> {
        Self::load(&env, &tenant_id, &confirmation_id)
    }

    fn req_hash(env: &Env, tenant_id: &BytesN<32>, request_id: &BytesN<32>, request: &ConfirmFundingRequest) -> BytesN<32> {
        let mut p = soroban_sdk::Bytes::new(env);
        p.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.confirmation_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.intent_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.placement_id.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.asset.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.destination_commitment.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.finality_ref_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.reason_hash.to_array()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.expected_amount.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.confirmed_amount.to_be_bytes()));
        p.append(&soroban_sdk::Bytes::from_array(env, &request.expected_version.to_be_bytes()));
        env.crypto().sha256(&p).into()
    }

    fn load(env: &Env, tenant_id: &BytesN<32>, confirmation_id: &BytesN<32>) -> Result<FundingConfirmation, ContractError> {
        let key = DataKey::Confirmation(tenant_id.clone(), confirmation_id.clone());
        let v: FundingConfirmation = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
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
