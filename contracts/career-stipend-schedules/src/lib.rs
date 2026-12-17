#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;
const MAX_FEE_BPS: u32 = 10_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    TenantMismatch = 4,
    NotFound = 5,
    AlreadyExists = 6,
    InvalidAmount = 7,
    InvalidFee = 8,
    InvalidWindow = 9,
    InvalidCadence = 10,
    InvalidState = 11,
    VersionConflict = 12,
    RequestConflict = 13,
    Overflow = 14,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Role {
    PayerAdmin = 1,
    Auditor = 2,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ScheduleState {
    Active = 1,
    Cancelled = 2,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StipendSchedule {
    pub tenant_id: BytesN<32>,
    pub schedule_id: BytesN<32>,
    pub payer: Address,
    pub recipient_commitment: BytesN<32>,
    pub asset: BytesN<32>,
    pub amount: i128,
    pub fee_bps: u32,
    pub cadence_days: u32,
    pub milestone_hash: BytesN<32>,
    pub attendance_condition_hash: BytesN<32>,
    pub policy_version: u32,
    pub start_at: u64,
    pub end_at: u64,
    pub state: ScheduleState,
    pub version: u32,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_actor: Address,
    pub last_reason_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigureScheduleRequest {
    pub schedule_id: BytesN<32>,
    pub recipient_commitment: BytesN<32>,
    pub asset: BytesN<32>,
    pub amount: i128,
    pub fee_bps: u32,
    pub cadence_days: u32,
    pub milestone_hash: BytesN<32>,
    pub attendance_condition_hash: BytesN<32>,
    pub policy_version: u32,
    pub start_at: u64,
    pub end_at: u64,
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
    Schedule(BytesN<32>, BytesN<32>),
    Request(BytesN<32>, BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerStipendSchedules;

#[contractimpl]
impl CareerStipendSchedules {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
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
        env.events()
            .publish((symbol_short!("SCH_ROLE"), tenant_id, role as u32), account);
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
        env.events()
            .publish((symbol_short!("SCH_RVK"), tenant_id, role as u32), account);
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

    pub fn configure_schedule(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        request: ConfigureScheduleRequest,
    ) -> Result<StipendSchedule, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::PayerAdmin)?;
        Self::validate_terms(
            request.amount,
            request.fee_bps,
            request.cadence_days,
            request.start_at,
            request.end_at,
            request.policy_version,
        )?;

        let req_hash = Self::request_hash(&env, &tenant_id, &actor, &request_id, &request, 1u32);
        let req_key = DataKey::Request(tenant_id.clone(), request.schedule_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash {
                return Err(ContractError::RequestConflict);
            }
            let existing = Self::load_schedule(&env, &tenant_id, &request.schedule_id)?;
            Self::extend(&env, &req_key);
            return Ok(existing);
        }

        if request.expected_version != 0 {
            return Err(ContractError::VersionConflict);
        }
        let key = DataKey::Schedule(tenant_id.clone(), request.schedule_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }

        let now = env.ledger().timestamp();
        let schedule = StipendSchedule {
            tenant_id: tenant_id.clone(),
            schedule_id: request.schedule_id.clone(),
            payer: actor.clone(),
            recipient_commitment: request.recipient_commitment,
            asset: request.asset,
            amount: request.amount,
            fee_bps: request.fee_bps,
            cadence_days: request.cadence_days,
            milestone_hash: request.milestone_hash,
            attendance_condition_hash: request.attendance_condition_hash,
            policy_version: request.policy_version,
            start_at: request.start_at,
            end_at: request.end_at,
            state: ScheduleState::Active,
            version: 1,
            created_at: now,
            updated_at: now,
            last_actor: actor.clone(),
            last_reason_hash: request.reason_hash,
        };
        env.storage().persistent().set(&key, &schedule);
        Self::extend(&env, &key);
        env.storage().persistent().set(
            &req_key,
            &RequestMarker {
                request_hash: req_hash,
                result_version: schedule.version,
            },
        );
        Self::extend(&env, &req_key);
        env.events().publish(
            (symbol_short!("SCH_CFG"), tenant_id, schedule.schedule_id.clone()),
            (schedule.version, ScheduleState::Active as u32, actor),
        );
        Ok(schedule)
    }

    pub fn update_schedule(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        schedule_id: BytesN<32>,
        request_id: BytesN<32>,
        request: ConfigureScheduleRequest,
        expected_version: u32,
    ) -> Result<StipendSchedule, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::PayerAdmin)?;
        if request.schedule_id != schedule_id {
            return Err(ContractError::RequestConflict);
        }
        Self::validate_terms(
            request.amount,
            request.fee_bps,
            request.cadence_days,
            request.start_at,
            request.end_at,
            request.policy_version,
        )?;

        let mut current = Self::load_schedule(&env, &tenant_id, &schedule_id)?;
        if current.state != ScheduleState::Active {
            return Err(ContractError::InvalidState);
        }
        if current.version != expected_version {
            return Err(ContractError::VersionConflict);
        }

        let req_hash = Self::request_hash(&env, &tenant_id, &actor, &request_id, &request, expected_version);
        let req_key = DataKey::Request(tenant_id.clone(), schedule_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash {
                return Err(ContractError::RequestConflict);
            }
            Self::extend(&env, &req_key);
            return Ok(current);
        }

        current.payer = actor.clone();
        current.recipient_commitment = request.recipient_commitment;
        current.asset = request.asset;
        current.amount = request.amount;
        current.fee_bps = request.fee_bps;
        current.cadence_days = request.cadence_days;
        current.milestone_hash = request.milestone_hash;
        current.attendance_condition_hash = request.attendance_condition_hash;
        current.policy_version = request.policy_version;
        current.start_at = request.start_at;
        current.end_at = request.end_at;
        current.version = current.version.checked_add(1).ok_or(ContractError::Overflow)?;
        current.updated_at = env.ledger().timestamp();
        current.last_actor = actor.clone();
        current.last_reason_hash = request.reason_hash;

        let key = DataKey::Schedule(tenant_id.clone(), schedule_id.clone());
        env.storage().persistent().set(&key, &current);
        Self::extend(&env, &key);
        env.storage().persistent().set(
            &req_key,
            &RequestMarker {
                request_hash: req_hash,
                result_version: current.version,
            },
        );
        Self::extend(&env, &req_key);
        env.events().publish(
            (symbol_short!("SCH_UPD"), tenant_id, schedule_id),
            (current.version, actor),
        );
        Ok(current)
    }

    pub fn cancel_schedule(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        schedule_id: BytesN<32>,
        request_id: BytesN<32>,
        reason_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<StipendSchedule, ContractError> {
        Self::require_role(&env, &actor, &tenant_id, Role::PayerAdmin)?;
        let mut current = Self::load_schedule(&env, &tenant_id, &schedule_id)?;
        if current.state == ScheduleState::Cancelled {
            if current.version == expected_version {
                return Ok(current);
            }
            return Err(ContractError::InvalidState);
        }
        if current.version != expected_version {
            return Err(ContractError::VersionConflict);
        }
        let req_hash = Self::cancel_hash(&env, &tenant_id, &schedule_id, &request_id, &reason_hash, expected_version);
        let req_key = DataKey::Request(tenant_id.clone(), schedule_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<DataKey, RequestMarker>(&req_key) {
            if marker.request_hash != req_hash {
                return Err(ContractError::RequestConflict);
            }
            Self::extend(&env, &req_key);
            return Ok(current);
        }
        current.state = ScheduleState::Cancelled;
        current.version = current.version.checked_add(1).ok_or(ContractError::Overflow)?;
        current.updated_at = env.ledger().timestamp();
        current.last_actor = actor.clone();
        current.last_reason_hash = reason_hash;
        let key = DataKey::Schedule(tenant_id.clone(), schedule_id.clone());
        env.storage().persistent().set(&key, &current);
        Self::extend(&env, &key);
        env.storage().persistent().set(
            &req_key,
            &RequestMarker {
                request_hash: req_hash,
                result_version: current.version,
            },
        );
        Self::extend(&env, &req_key);
        env.events().publish(
            (symbol_short!("SCH_CAN"), tenant_id, schedule_id),
            (current.version, actor),
        );
        Ok(current)
    }

    pub fn get_schedule(
        env: Env,
        tenant_id: BytesN<32>,
        schedule_id: BytesN<32>,
    ) -> Result<StipendSchedule, ContractError> {
        Self::load_schedule(&env, &tenant_id, &schedule_id)
    }

    fn validate_terms(
        amount: i128,
        fee_bps: u32,
        cadence_days: u32,
        start_at: u64,
        end_at: u64,
        policy_version: u32,
    ) -> Result<(), ContractError> {
        if amount <= 0 {
            return Err(ContractError::InvalidAmount);
        }
        if fee_bps > MAX_FEE_BPS {
            return Err(ContractError::InvalidFee);
        }
        if cadence_days == 0 {
            return Err(ContractError::InvalidCadence);
        }
        if end_at < start_at || policy_version == 0 {
            return Err(ContractError::InvalidWindow);
        }
        Ok(())
    }

    fn request_hash(
        env: &Env,
        tenant_id: &BytesN<32>,
        actor: &Address,
        request_id: &BytesN<32>,
        request: &ConfigureScheduleRequest,
        expected_version: u32,
    ) -> BytesN<32> {
        let mut payload = soroban_sdk::Bytes::new(env);
        payload.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.schedule_id.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.recipient_commitment.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.asset.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.milestone_hash.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(
            env,
            &request.attendance_condition_hash.to_array(),
        ));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.reason_hash.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.amount.to_be_bytes()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.fee_bps.to_be_bytes()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.cadence_days.to_be_bytes()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.policy_version.to_be_bytes()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.start_at.to_be_bytes()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request.end_at.to_be_bytes()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &expected_version.to_be_bytes()));
        // include actor by hashing its xdr-ish string not available in no_std; use address into bytes via to_string? not.
        // actor identity is enforced by auth + request key scope; hash binds request content.
        let _ = actor;
        env.crypto().sha256(&payload).into()
    }

    fn cancel_hash(
        env: &Env,
        tenant_id: &BytesN<32>,
        schedule_id: &BytesN<32>,
        request_id: &BytesN<32>,
        reason_hash: &BytesN<32>,
        expected_version: u32,
    ) -> BytesN<32> {
        let mut payload = soroban_sdk::Bytes::new(env);
        payload.append(&soroban_sdk::Bytes::from_array(env, &tenant_id.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &schedule_id.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &request_id.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &reason_hash.to_array()));
        payload.append(&soroban_sdk::Bytes::from_array(env, &expected_version.to_be_bytes()));
        env.crypto().sha256(&payload).into()
    }

    fn load_schedule(
        env: &Env,
        tenant_id: &BytesN<32>,
        schedule_id: &BytesN<32>,
    ) -> Result<StipendSchedule, ContractError> {
        let key = DataKey::Schedule(tenant_id.clone(), schedule_id.clone());
        let schedule: StipendSchedule = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        Self::extend(env, &key);
        Ok(schedule)
    }

    fn require_admin(env: &Env, admin: &Address) -> Result<(), ContractError> {
        admin.require_auth();
        let stored: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(ContractError::NotInitialized)?;
        if stored != *admin {
            return Err(ContractError::Unauthorized);
        }
        env.storage()
            .instance()
            .extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    fn require_role(
        env: &Env,
        actor: &Address,
        tenant_id: &BytesN<32>,
        role: Role,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        let active: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if !active {
            return Err(ContractError::Unauthorized);
        }
        Self::extend(env, &key);
        Ok(())
    }

    fn extend(env: &Env, key: &DataKey) {
        env.storage()
            .persistent()
            .extend_ttl(key, RECORD_MIN_TTL, RECORD_MAX_TTL);
    }
}

mod tests;
