#![no_std]
#[cfg(test)]
mod tests;

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env, Vec,
};

const VERSION: u32 = 1;
const MIN_TTL: u32 = 3_110_400;
const MAX_TTL: u32 = 6_220_800;
const MAX_SIGNERS: u32 = 8;
const MAX_DRAFTS: u32 = 64;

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
    NotASigner = 12,
    AlreadySigned = 13,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Employer = 1,
    Signer = 2,
    Auditor = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grant {
    pub active: bool,
    pub expires_at: u64,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Draft = 1,
    Submitted = 2,
    Signed = 3,
    Withdrawn = 4,
    Expired = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferInput {
    pub tenant: BytesN<32>,
    pub offer: BytesN<32>,
    pub employer_id: BytesN<32>,
    pub candidate_id: BytesN<32>,
    pub role_code: u32,
    pub compensation_hash: BytesN<32>,
    pub benefits_hash: BytesN<32>,
    pub location_code: u32,
    pub work_mode: u32,
    pub start_date: u64,
    pub conditions_hash: BytesN<32>,
    pub reason_hash: BytesN<32>,
    pub expires_at: u64,
    pub threshold: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draft {
    pub tenant: BytesN<32>,
    pub offer: BytesN<32>,
    pub creator: Address,
    pub employer_id: BytesN<32>,
    pub candidate_id: BytesN<32>,
    pub role_code: u32,
    pub compensation_hash: BytesN<32>,
    pub benefits_hash: BytesN<32>,
    pub location_code: u32,
    pub work_mode: u32,
    pub start_date: u64,
    pub conditions_hash: BytesN<32>,
    pub reason_hash: BytesN<32>,
    pub expires_at: u64,
    pub threshold: u32,
    pub signers: Vec<Address>,
    pub approvals: Vec<Address>,
    pub state: State,
    pub created_at: u64,
    pub updated_at: u64,
    pub version: u32,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Grant(Address, BytesN<32>, Role),
    Draft(BytesN<32>, BytesN<32>),
    Count(BytesN<32>),
}

#[contract]
pub struct CareerOfferDrafts;

#[contractimpl]
impl CareerOfferDrafts {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(MIN_TTL, MAX_TTL);
        env.events().publish((symbol_short!("OFFINIT"),), (admin, VERSION));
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
        env.events().publish((symbol_short!("OFFROLE"),), (tenant, account, role as u32, active));
        Ok(())
    }

    /// Create a draft. Compensation, benefits, conditions and the private
    /// rationale are off-chain; only commitments and neutral codes are stored.
    pub fn create(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        input: OfferInput,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Employer])?;
        if input.tenant != tenant || input.threshold == 0 || input.threshold > MAX_SIGNERS
            || input.expires_at <= env.ledger().timestamp()
        {
            return Err(ContractError::InvalidInput);
        }
        let key = DataKey::Draft(tenant.clone(), input.offer.clone());
        if let Some(existing) = env.storage().persistent().get::<_, Draft>(&key) {
            if existing.creator == caller && existing.employer_id == input.employer_id
                && existing.candidate_id == input.candidate_id
                && existing.role_code == input.role_code
                && existing.compensation_hash == input.compensation_hash
                && existing.benefits_hash == input.benefits_hash
                && existing.conditions_hash == input.conditions_hash
                && existing.start_date == input.start_date
                && existing.expires_at == input.expires_at
            {
                return Ok(existing.version);
            }
            return Err(ContractError::AlreadyExists);
        }
        let count: u32 = env.storage().persistent().get(&DataKey::Count(tenant.clone())).unwrap_or(0);
        if count >= MAX_DRAFTS {
            return Err(ContractError::LimitReached);
        }
        let now = env.ledger().timestamp();
        let record = Draft {
            tenant: tenant.clone(),
            offer: input.offer.clone(),
            creator: caller.clone(),
            employer_id: input.employer_id,
            candidate_id: input.candidate_id,
            role_code: input.role_code,
            compensation_hash: input.compensation_hash,
            benefits_hash: input.benefits_hash,
            location_code: input.location_code,
            work_mode: input.work_mode,
            start_date: input.start_date,
            conditions_hash: input.conditions_hash,
            reason_hash: input.reason_hash,
            expires_at: input.expires_at,
            threshold: input.threshold,
            signers: Vec::new(&env),
            approvals: Vec::new(&env),
            state: State::Draft,
            created_at: now,
            updated_at: now,
            version: 1,
        };
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().set(&DataKey::Count(tenant.clone()), &(count + 1));
        env.events().publish(
            (symbol_short!("OFFNEW"),),
            (tenant, input.offer, input.role_code, input.work_mode, 1u32),
        );
        Ok(1)
    }

    pub fn add_signer(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        offer: BytesN<32>,
        signer: Address,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Employer])?;
        let key = DataKey::Draft(tenant.clone(), offer.clone());
        let mut record: Draft = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant || record.creator != caller {
            return Err(ContractError::Unauthorized);
        }
        if record.state != State::Draft {
            return Err(ContractError::InvalidTransition);
        }
        if record.signers.contains(&signer) {
            return Ok(record.version);
        }
        if record.signers.len() >= MAX_SIGNERS {
            return Err(ContractError::LimitReached);
        }
        record.signers.push_back(signer);
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("OFFSIGNER"),), (tenant, offer, record.version));
        Ok(record.version)
    }

    pub fn submit(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        offer: BytesN<32>,
        version: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Employer])?;
        let key = DataKey::Draft(tenant.clone(), offer.clone());
        let mut record: Draft = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant || record.creator != caller {
            return Err(ContractError::Unauthorized);
        }
        if record.state == State::Submitted {
            return Ok(record.version);
        }
        if record.state != State::Draft {
            return Err(ContractError::InvalidTransition);
        }
        if record.version != version {
            return Err(ContractError::Stale);
        }
        if env.ledger().timestamp() >= record.expires_at || record.signers.is_empty() {
            return Err(ContractError::Expired);
        }
        record.state = State::Submitted;
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("OFFSUB"),), (tenant, offer, record.version));
        Ok(record.version)
    }

    /// Each authorized signer may sign once; signing is idempotent on retry.
    pub fn sign(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        offer: BytesN<32>,
        version: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Signer])?;
        let key = DataKey::Draft(tenant.clone(), offer.clone());
        let mut record: Draft = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant || !record.signers.contains(&caller) {
            return Err(ContractError::NotASigner);
        }
        if record.approvals.contains(&caller) {
            return Ok(record.version);
        }
        if record.state != State::Submitted {
            return Err(ContractError::InvalidTransition);
        }
        if record.version != version {
            return Err(ContractError::Stale);
        }
        if env.ledger().timestamp() >= record.expires_at {
            return Err(ContractError::Expired);
        }
        record.approvals.push_back(caller.clone());
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        let signed = record.approvals.len() >= record.threshold;
        if signed {
            record.state = State::Signed;
        }
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        let topic = if signed { symbol_short!("OFFSEAL") } else { symbol_short!("OFFAPPR") };
        env.events().publish((topic,), (tenant, offer, caller, record.approvals.len(), record.version));
        Ok(record.version)
    }

    pub fn withdraw(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        offer: BytesN<32>,
        version: u32,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Employer])?;
        let key = DataKey::Draft(tenant.clone(), offer.clone());
        let mut record: Draft = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant || record.creator != caller {
            return Err(ContractError::Unauthorized);
        }
        if record.state == State::Withdrawn {
            return Ok(record.version);
        }
        if record.state != State::Draft && record.state != State::Submitted {
            return Err(ContractError::InvalidTransition);
        }
        if record.version != version {
            return Err(ContractError::Stale);
        }
        record.state = State::Withdrawn;
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("OFFWDR"),), (tenant, offer, record.version));
        Ok(record.version)
    }

    pub fn expire(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        offer: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Employer, Role::Signer, Role::Auditor])?;
        let key = DataKey::Draft(tenant.clone(), offer.clone());
        let mut record: Draft = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        if record.state == State::Expired {
            return Ok(record.version);
        }
        if record.state == State::Signed || record.state == State::Withdrawn {
            return Err(ContractError::InvalidTransition);
        }
        if env.ledger().timestamp() < record.expires_at {
            return Err(ContractError::InvalidInput);
        }
        record.state = State::Expired;
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.events().publish((symbol_short!("OFFEXP"),), (tenant, offer, record.version));
        Ok(record.version)
    }

    pub fn get(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        offer: BytesN<32>,
    ) -> Result<Draft, ContractError> {
        Self::require_any(&env, &caller, &tenant, &[Role::Employer, Role::Signer, Role::Auditor])?;
        env.storage().persistent().get(&DataKey::Draft(tenant, offer)).ok_or(ContractError::NotFound)
    }
}

impl CareerOfferDrafts {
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
