#![no_std]
//! CAREER-098: On-chain reconciliation record primitive for career financial ledgers.
//! Stores only hashes/IDs/status metadata; private financial documents stay off-chain.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
const MAX_RUNS: u32 = 10_000;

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
pub enum ReconciliationStatus {
    Open = 1,
    Matched = 2,
    Mismatch = 3,
    Resolved = 4,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciliationRun {
    pub tenant_id: BytesN<32>,
    pub run_id: BytesN<32>,
    pub ledger_hash: BytesN<32>,
    pub external_hash: BytesN<32>,
    pub mismatch_hash: BytesN<32>,
    pub status: ReconciliationStatus,
    pub version: u32,
    pub opened_by: Address,
    pub updated_by: Address,
    pub opened_at: u64,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Run(BytesN<32>, BytesN<32>),
    Latest(BytesN<32>),
    Count(BytesN<32>),
}

#[contract]
pub struct CareerFinancialReconciliation;

#[contractimpl]
impl CareerFinancialReconciliation {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    pub fn set_operator(
        env: Env,
        admin: Address,
        account: Address,
        active: bool,
    ) -> Result<(), Error> {
        let stored: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        if stored != admin {
            return Err(Error::Unauthorized);
        }
        admin.require_auth();
        let key = DataKey::Operator(account.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events()
            .publish((symbol_short!("op_set"),), (account, active));
        Ok(())
    }

    /// Opens a reconciliation run. Idempotent on same run payload.
    pub fn open_run(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        run_id: BytesN<32>,
        ledger_hash: BytesN<32>,
        external_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<ReconciliationRun, Error> {
        require_operator(&env, &operator)?;
        let latest_key = DataKey::Latest(tenant_id.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let key = DataKey::Run(tenant_id.clone(), run_id.clone());
        if let Some(existing) = env.storage().persistent().get::<_, ReconciliationRun>(&key) {
            if existing.ledger_hash == ledger_hash
                && existing.external_hash == external_hash
                && existing.opened_by == operator
            {
                extend_run(&env, &key, &latest_key, &tenant_id);
                return Ok(existing);
            }
            return Err(Error::AlreadyExists);
        }
        let count_key = DataKey::Count(tenant_id.clone());
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        if count >= MAX_RUNS {
            return Err(Error::CapExceeded);
        }
        let version = latest.checked_add(1).ok_or(Error::CapExceeded)?;
        let now = env.ledger().timestamp();
        let run = ReconciliationRun {
            tenant_id: tenant_id.clone(),
            run_id: run_id.clone(),
            ledger_hash,
            external_hash,
            mismatch_hash: BytesN::from_array(&env, &[0u8; 32]),
            status: ReconciliationStatus::Open,
            version,
            opened_by: operator.clone(),
            updated_by: operator,
            opened_at: now,
            updated_at: now,
        };
        env.storage().persistent().set(&key, &run);
        env.storage().persistent().set(&latest_key, &version);
        env.storage().persistent().set(&count_key, &(count + 1));
        extend_run(&env, &key, &latest_key, &tenant_id);
        env.storage()
            .persistent()
            .extend_ttl(&count_key, TTL_MIN, TTL_MAX);
        env.events().publish(
            (symbol_short!("rec_open"),),
            (tenant_id, run_id, version),
        );
        Ok(run)
    }

    /// Records reconciliation outcome. Only Open/Mismatch runs can transition.
    pub fn resolve_run(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        run_id: BytesN<32>,
        status: ReconciliationStatus,
        mismatch_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<ReconciliationRun, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Run(tenant_id.clone(), run_id.clone());
        let mut run: ReconciliationRun =
            env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if run.version != expected_version {
            return Err(Error::VersionConflict);
        }
        match (run.status, status) {
            (ReconciliationStatus::Open, ReconciliationStatus::Matched)
            | (ReconciliationStatus::Open, ReconciliationStatus::Mismatch)
            | (ReconciliationStatus::Mismatch, ReconciliationStatus::Resolved)
            | (ReconciliationStatus::Mismatch, ReconciliationStatus::Mismatch) => {}
            _ => return Err(Error::InvalidState),
        }
        // Idempotent no-op for same mismatch report.
        if run.status == status && run.mismatch_hash == mismatch_hash && run.updated_by == operator {
            extend_run(&env, &key, &DataKey::Latest(tenant_id.clone()), &tenant_id);
            return Ok(run);
        }
        run.status = status;
        run.mismatch_hash = mismatch_hash;
        run.updated_by = operator;
        run.updated_at = env.ledger().timestamp();
        run.version = run.version.checked_add(1).ok_or(Error::CapExceeded)?;
        env.storage().persistent().set(&key, &run);
        let latest_key = DataKey::Latest(tenant_id.clone());
        // keep global latest monotonic for tenant run ordering
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if run.version > latest {
            env.storage().persistent().set(&latest_key, &run.version);
        }
        extend_run(&env, &key, &latest_key, &tenant_id);
        env.events().publish(
            (symbol_short!("rec_res"),),
            (tenant_id, run_id, status, run.version),
        );
        Ok(run)
    }

    pub fn get_run(env: Env, tenant_id: BytesN<32>, run_id: BytesN<32>) -> Option<ReconciliationRun> {
        env.storage().persistent().get(&DataKey::Run(tenant_id, run_id))
    }
}

fn require_operator(env: &Env, account: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) {
        return Err(Error::NotInitialized);
    }
    account.require_auth();
    let active: bool = env
        .storage()
        .persistent()
        .get(&DataKey::Operator(account.clone()))
        .unwrap_or(false);
    if !active {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn extend_run(env: &Env, key: &DataKey, latest_key: &DataKey, tenant_id: &BytesN<32>) {
    env.storage().persistent().extend_ttl(key, TTL_MIN, TTL_MAX);
    env.storage()
        .persistent()
        .extend_ttl(latest_key, TTL_MIN, TTL_MAX);
    let count_key = DataKey::Count(tenant_id.clone());
    env.storage()
        .persistent()
        .extend_ttl(&count_key, TTL_MIN, TTL_MAX);
}
