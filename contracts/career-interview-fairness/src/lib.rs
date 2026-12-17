#![no_std]
#[cfg(test)]
mod tests;

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const VERSION: u32 = 1;
const MIN_TTL: u32 = 3_110_400;
const MAX_TTL: u32 = 6_220_800;
/// Cohorts smaller than this are never published.
const MIN_COHORT: u32 = 10;
const MAX_COHORT: u32 = 100_000;
const MAX_SNAPSHOTS: u32 = 64;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    InvalidInput = 4,
    NotFound = 5,
    AlreadyExists = 6,
    InvalidTransition = 7,
    Expired = 8,
    Stale = 9,
    LimitReached = 10,
    TenantMismatch = 11,
    Suppressed = 12,
    SeparationOfDuty = 13,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Analyst = 1,
    Auditor = 2,
    Viewer = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grant {
    pub active: bool,
    pub expires_at: u64,
}

/// Only authorized, non-protected dimensions are representable.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dimension {
    Overall = 1,
    Stage = 2,
    WorkMode = 3,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Draft = 1,
    Published = 2,
    Expired = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetricsInput {
    pub tenant: BytesN<32>,
    pub period: BytesN<32>,
    pub report: BytesN<32>,
    pub dimension: Dimension,
    pub cohort: u32,
    pub stage_seconds_total: u64,
    pub score_sum: i128,
    pub score_squares: i128,
    pub dropoffs: u32,
    pub accommodations: u32,
    pub passed: u32,
    pub failed: u32,
    pub withdrawn: u32,
    pub analysis_hash: BytesN<32>,
    pub expires_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Metrics {
    pub tenant: BytesN<32>,
    pub period: BytesN<32>,
    pub report: BytesN<32>,
    pub analyst: Address,
    pub dimension: Dimension,
    pub cohort: u32,
    pub stage_seconds_total: u64,
    pub score_sum: i128,
    pub score_squares: i128,
    pub dropoffs: u32,
    pub accommodations: u32,
    pub passed: u32,
    pub failed: u32,
    pub withdrawn: u32,
    pub analysis_hash: BytesN<32>,
    pub state: State,
    pub created_at: u64,
    pub updated_at: u64,
    pub expires_at: u64,
    pub version: u32,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Grant(Address, BytesN<32>, Role),
    Metrics(BytesN<32>, BytesN<32>, BytesN<32>),
    Count(BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerInterviewFairness;

#[contractimpl]
impl CareerInterviewFairness {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(MIN_TTL, MAX_TTL);
        env.events().publish((symbol_short!("FAIRINIT"),), (admin, VERSION));
        Ok(())
    }

    pub fn version(_env: Env) -> u32 {
        VERSION
    }

    pub fn set_role(
        env: Env,
        admin: Address,
        account: Address,
        tenant: BytesN<32>,
        role: Role,
        active: bool,
        expires_at: u64,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &admin)?;
        let now = env.ledger().timestamp();
        if active && expires_at != 0 && expires_at <= now {
            return Err(ContractError::InvalidInput);
        }
        let key = DataKey::Grant(account.clone(), tenant.clone(), role);
        env.storage().persistent().set(
            &key,
            &Grant { active, expires_at: if active { expires_at } else { 0 } },
        );
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("FAIRROLE"),), (tenant, account, role as u32, active));
        Ok(())
    }

    /// Submit aggregate, suppression-checked metrics. No private payload or
    /// protected attribute can be represented in `MetricsInput`.
    pub fn submit(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        input: MetricsInput,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Analyst])?;
        if input.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        let now = env.ledger().timestamp();
        if input.cohort < MIN_COHORT || input.cohort > MAX_COHORT
            || input.expires_at <= now || input.expires_at > now + MAX_TTL as u64
            || input.passed + input.failed + input.withdrawn > input.cohort
            || [input.passed, input.failed, input.withdrawn, input.accommodations]
                .iter().any(|v| *v != 0 && *v < MIN_COHORT)
        {
            return Err(ContractError::Suppressed);
        }
        let key = DataKey::Metrics(tenant.clone(), input.period.clone(), input.report.clone());
        if let Some(existing) = env.storage().persistent().get::<_, Metrics>(&key) {
            if existing.analyst == caller && existing.cohort == input.cohort
                && existing.dimension == input.dimension
                && existing.analysis_hash == input.analysis_hash
                && existing.score_sum == input.score_sum
                && existing.expires_at == input.expires_at
            {
                return Ok(existing.version);
            }
            return Err(ContractError::AlreadyExists);
        }
        let count: u32 = env.storage().persistent().get(&DataKey::Count(tenant.clone(), input.period.clone())).unwrap_or(0);
        if count >= MAX_SNAPSHOTS {
            return Err(ContractError::LimitReached);
        }
        let record = Metrics {
            tenant: tenant.clone(),
            period: input.period.clone(),
            report: input.report.clone(),
            analyst: caller.clone(),
            dimension: input.dimension,
            cohort: input.cohort,
            stage_seconds_total: input.stage_seconds_total,
            score_sum: input.score_sum,
            score_squares: input.score_squares,
            dropoffs: input.dropoffs,
            accommodations: input.accommodations,
            passed: input.passed,
            failed: input.failed,
            withdrawn: input.withdrawn,
            analysis_hash: input.analysis_hash,
            state: State::Draft,
            created_at: now,
            updated_at: now,
            expires_at: input.expires_at,
            version: 1,
        };
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().set(&DataKey::Count(tenant.clone(), input.period.clone()), &(count + 1));
        env.events().publish(
            (symbol_short!("FAIRSUB"),),
            (tenant, input.period, input.report, input.dimension as u32, input.cohort, 1u32),
        );
        Ok(1)
    }

    /// An auditor other than the submitting analyst publishes the report.
    pub fn publish(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        period: BytesN<32>,
        report: BytesN<32>,
        version: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Auditor])?;
        let key = DataKey::Metrics(tenant.clone(), period.clone(), report.clone());
        let mut record: Metrics = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        if record.state == State::Published {
            return Ok(record.version);
        }
        if record.state != State::Draft || record.version != version {
            return Err(ContractError::Stale);
        }
        if caller == record.analyst {
            return Err(ContractError::SeparationOfDuty);
        }
        if record.cohort < MIN_COHORT {
            return Err(ContractError::Suppressed);
        }
        if env.ledger().timestamp() >= record.expires_at {
            return Err(ContractError::Expired);
        }
        record.state = State::Published;
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.events().publish(
            (symbol_short!("FAIRPUB"),),
            (tenant, period, report, record.dimension as u32, record.cohort, record.version),
        );
        Ok(record.version)
    }

    pub fn get(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        period: BytesN<32>,
        report: BytesN<32>,
    ) -> Result<Metrics, ContractError> {
        Self::require_any(&env, &caller, &tenant, &[Role::Analyst, Role::Auditor, Role::Viewer])?;
        env.storage().persistent().get(&DataKey::Metrics(tenant, period, report)).ok_or(ContractError::NotFound)
    }
}

impl CareerInterviewFairness {
    fn extend(env: &Env, key: &DataKey) {
        env.storage().persistent().extend_ttl(key, MIN_TTL, MAX_TTL);
    }

    fn require_admin(env: &Env, caller: &Address) -> Result<(), ContractError> {
        let admin: Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::NotInitialized)?;
        if &admin != caller {
            return Err(ContractError::Unauthorized);
        }
        caller.require_auth();
        env.storage().instance().extend_ttl(MIN_TTL, MAX_TTL);
        Ok(())
    }

    fn require_any(
        env: &Env,
        account: &Address,
        tenant: &BytesN<32>,
        roles: &[Role],
    ) -> Result<Role, ContractError> {
        let now = env.ledger().timestamp();
        for role in roles {
            if let Some(grant) = env.storage().persistent().get::<_, Grant>(&DataKey::Grant(account.clone(), tenant.clone(), *role)) {
                if grant.active && (grant.expires_at == 0 || grant.expires_at > now) {
                    return Ok(*role);
                }
            }
        }
        Err(ContractError::Unauthorized)
    }
}
