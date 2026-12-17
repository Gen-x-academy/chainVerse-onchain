#![no_std]
//! CAREER-099: On-chain solvency invariant primitive for career payments.
//! Tracks per-tenant/per-asset aggregate balances only; no private payment documents.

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
    InvalidState = 5,
    VersionConflict = 6,
    AmountInvalid = 7,
    Insolvent = 8,
    Overflow = 9,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SolvencyLedger {
    pub tenant_id: BytesN<32>,
    pub asset_id: BytesN<32>,
    pub held: i128,
    pub pending_release: i128,
    pub pending_refund: i128,
    pub fees_reserved: i128,
    pub available: i128,
    pub version: u32,
    pub updated_by: Address,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Ledger(BytesN<32>, BytesN<32>),
    Action(BytesN<32>, BytesN<32>), // tenant, action_id idempotency
}

#[contract]
pub struct CareerPaymentSolvency;

#[contractimpl]
impl CareerPaymentSolvency {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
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

    /// Applies a balance mutation while enforcing the solvency invariant.
    /// Deltas are signed; negative values decrease a bucket.
    /// Invariant: held == pending_release + pending_refund + fees_reserved + available and no bucket < 0.
    pub fn apply_mutation(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        asset_id: BytesN<32>,
        action_id: BytesN<32>,
        held_delta: i128,
        pending_release_delta: i128,
        pending_refund_delta: i128,
        fees_reserved_delta: i128,
        available_delta: i128,
        expected_version: u32,
    ) -> Result<SolvencyLedger, Error> {
        require_operator(&env, &operator)?;
        let action_key = DataKey::Action(tenant_id.clone(), action_id.clone());
        if let Some(existing) = env.storage().persistent().get::<_, SolvencyLedger>(&action_key) {
            // Idempotent replay: same action returns the recorded result.
            env.storage().persistent().extend_ttl(&action_key, TTL_MIN, TTL_MAX);
            return Ok(existing);
        }

        let key = DataKey::Ledger(tenant_id.clone(), asset_id.clone());
        let mut ledger = env.storage().persistent().get::<_, SolvencyLedger>(&key).unwrap_or(SolvencyLedger {
            tenant_id: tenant_id.clone(),
            asset_id: asset_id.clone(),
            held: 0,
            pending_release: 0,
            pending_refund: 0,
            fees_reserved: 0,
            available: 0,
            version: 0,
            updated_by: operator.clone(),
            updated_at: 0,
        });
        if ledger.version != expected_version {
            return Err(Error::VersionConflict);
        }

        ledger.held = checked_add(ledger.held, held_delta)?;
        ledger.pending_release = checked_add(ledger.pending_release, pending_release_delta)?;
        ledger.pending_refund = checked_add(ledger.pending_refund, pending_refund_delta)?;
        ledger.fees_reserved = checked_add(ledger.fees_reserved, fees_reserved_delta)?;
        ledger.available = checked_add(ledger.available, available_delta)?;

        if ledger.held < 0 || ledger.pending_release < 0 || ledger.pending_refund < 0 || ledger.fees_reserved < 0 || ledger.available < 0 {
            return Err(Error::AmountInvalid);
        }
        let obligations = checked_add(checked_add(ledger.pending_release, ledger.pending_refund)?, checked_add(ledger.fees_reserved, ledger.available)?)?;
        if ledger.held != obligations {
            return Err(Error::Insolvent);
        }

        ledger.version = ledger.version.checked_add(1).ok_or(Error::Overflow)?;
        ledger.updated_by = operator;
        ledger.updated_at = env.ledger().timestamp();

        env.storage().persistent().set(&key, &ledger);
        env.storage().persistent().set(&action_key, &ledger);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.storage().persistent().extend_ttl(&action_key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("solv"),), (tenant_id, asset_id, action_id, ledger.version));
        Ok(ledger)
    }

    pub fn get_ledger(env: Env, tenant_id: BytesN<32>, asset_id: BytesN<32>) -> Option<SolvencyLedger> {
        env.storage().persistent().get(&DataKey::Ledger(tenant_id, asset_id))
    }
}

fn require_operator(env: &Env, account: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) { return Err(Error::NotInitialized); }
    account.require_auth();
    let active: bool = env.storage().persistent().get(&DataKey::Operator(account.clone())).unwrap_or(false);
    if !active { return Err(Error::Unauthorized); }
    Ok(())
}

fn checked_add(a: i128, b: i128) -> Result<i128, Error> {
    a.checked_add(b).ok_or(Error::Overflow)
}
