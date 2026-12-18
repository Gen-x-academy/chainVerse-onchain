#![no_std]
//! CAREER-100: On-chain rounding/dust policy primitive for career payments.
//! Defines per-asset precision/minimum transfer and records deterministic dust disposition.

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env};

#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    InvalidInput = 5,
    VersionConflict = 6,
    Overflow = 7,
    BelowMinimum = 8,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DustDisposition {
    CarryForward = 1,
    Treasury = 2,
    RefundPayer = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoundingPolicy {
    pub tenant_id: BytesN<32>,
    pub asset_id: BytesN<32>,
    pub decimals: u32,
    pub min_transfer: i128,
    pub dust_disposition: DustDisposition,
    pub dust_recipient_hash: BytesN<32>, // commitment to off-chain recipient/account
    pub version: u32,
    pub updated_by: Address,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DustRecord {
    pub tenant_id: BytesN<32>,
    pub asset_id: BytesN<32>,
    pub disposition_id: BytesN<32>,
    pub total_amount: i128,
    pub units: u32,
    pub per_unit: i128,
    pub distributed: i128,
    pub dust: i128,
    pub disposition: DustDisposition,
    pub version: u32,
    pub recorded_by: Address,
    pub recorded_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Policy(BytesN<32>, BytesN<32>),
    Dust(BytesN<32>, BytesN<32>), // tenant, disposition_id
}

#[contract]
pub struct CareerPaymentRounding;

#[contractimpl]
impl CareerPaymentRounding {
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

    pub fn set_policy(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        asset_id: BytesN<32>,
        decimals: u32,
        min_transfer: i128,
        dust_disposition: DustDisposition,
        dust_recipient_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<RoundingPolicy, Error> {
        require_operator(&env, &operator)?;
        if decimals > 18 || min_transfer < 0 { return Err(Error::InvalidInput); }
        let key = DataKey::Policy(tenant_id.clone(), asset_id.clone());
        let current_version = env.storage().persistent().get::<_, RoundingPolicy>(&key).map(|p| p.version).unwrap_or(0);
        if current_version != expected_version { return Err(Error::VersionConflict); }
        let policy = RoundingPolicy {
            tenant_id: tenant_id.clone(),
            asset_id: asset_id.clone(),
            decimals,
            min_transfer,
            dust_disposition,
            dust_recipient_hash,
            version: current_version.checked_add(1).ok_or(Error::Overflow)?,
            updated_by: operator,
            updated_at: env.ledger().timestamp(),
        };
        env.storage().persistent().set(&key, &policy);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("roundpol"),), (tenant_id, asset_id, policy.version));
        Ok(policy)
    }

    /// Deterministically allocates `total_amount` across `units`, returning per-unit amount,
    /// distributed total, and dust remainder. Fails if per-unit is below min_transfer (when units > 0).
    pub fn quote_allocation(
        env: Env,
        tenant_id: BytesN<32>,
        asset_id: BytesN<32>,
        total_amount: i128,
        units: u32,
    ) -> Result<DustRecord, Error> {
        let policy = get_policy(&env, &tenant_id, &asset_id)?;
        compute_allocation(&env, &policy, total_amount, units, BytesN::from_array(&env, &[0u8; 32]), 0, env.current_contract_address())
    }

    /// Records a deterministic dust disposition for an allocation. Idempotent by disposition_id.
    pub fn record_dust_disposition(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        asset_id: BytesN<32>,
        disposition_id: BytesN<32>,
        total_amount: i128,
        units: u32,
    ) -> Result<DustRecord, Error> {
        require_operator(&env, &operator)?;
        let policy = get_policy(&env, &tenant_id, &asset_id)?;
        let key = DataKey::Dust(tenant_id.clone(), disposition_id.clone());
        if let Some(existing) = env.storage().persistent().get::<_, DustRecord>(&key) {
            if existing.asset_id == asset_id && existing.total_amount == total_amount && existing.units == units {
                env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
                return Ok(existing);
            }
            return Err(Error::VersionConflict);
        }
        let rec = compute_allocation(&env, &policy, total_amount, units, disposition_id.clone(), policy.version, operator.clone())?;
        env.storage().persistent().set(&key, &rec);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("dustrec"),), (tenant_id, asset_id, disposition_id, rec.dust, rec.disposition));
        Ok(rec)
    }

    pub fn get_policy(env: Env, tenant_id: BytesN<32>, asset_id: BytesN<32>) -> Option<RoundingPolicy> {
        env.storage().persistent().get(&DataKey::Policy(tenant_id, asset_id))
    }
}

fn require_operator(env: &Env, account: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) { return Err(Error::NotInitialized); }
    account.require_auth();
    let active: bool = env.storage().persistent().get(&DataKey::Operator(account.clone())).unwrap_or(false);
    if !active { return Err(Error::Unauthorized); }
    Ok(())
}

fn get_policy(env: &Env, tenant_id: &BytesN<32>, asset_id: &BytesN<32>) -> Result<RoundingPolicy, Error> {
    env.storage().persistent().get(&DataKey::Policy(tenant_id.clone(), asset_id.clone())).ok_or(Error::NotFound)
}

fn compute_allocation(
    env: &Env,
    policy: &RoundingPolicy,
    total_amount: i128,
    units: u32,
    disposition_id: BytesN<32>,
    version: u32,
    recorded_by: Address,
) -> Result<DustRecord, Error> {
    if total_amount < 0 { return Err(Error::InvalidInput); }
    if units == 0 {
        if total_amount > 0 { return Err(Error::InvalidInput); }
        return Ok(DustRecord {
            tenant_id: policy.tenant_id.clone(), asset_id: policy.asset_id.clone(), disposition_id,
            total_amount, units, per_unit: 0, distributed: 0, dust: 0,
            disposition: policy.dust_disposition, version, recorded_by, recorded_at: env.ledger().timestamp(),
        });
    }
    let per_unit = total_amount / (units as i128);
    let distributed = per_unit.checked_mul(units as i128).ok_or(Error::Overflow)?;
    let dust = total_amount.checked_sub(distributed).ok_or(Error::Overflow)?;
    if per_unit > 0 && per_unit < policy.min_transfer { return Err(Error::BelowMinimum); }
    Ok(DustRecord {
        tenant_id: policy.tenant_id.clone(),
        asset_id: policy.asset_id.clone(),
        disposition_id,
        total_amount,
        units,
        per_unit,
        distributed,
        dust,
        disposition: policy.dust_disposition,
        version,
        recorded_by,
        recorded_at: env.ledger().timestamp(),
    })
}
