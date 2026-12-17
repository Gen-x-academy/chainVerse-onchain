#![no_std]
#[cfg(test)]
mod tests;

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const VERSION: u32 = 1;
const MIN_TTL: u32 = 3_110_400;
const MAX_TTL: u32 = 6_220_800;
/// Minimum notice before the proposed start (24h).
const MIN_NOTICE: u64 = 86_400;
/// Maximum approval window (30d).
const MAX_WINDOW: u64 = 2_592_000;
const MAX_CHANGES: u32 = 16;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    Unauthorized = 2,
    InvalidInput = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidTransition = 6,
    Expired = 7,
    Stale = 8,
    LimitReached = 9,
    TenantMismatch = 10,
    AlreadyInitialized = 11,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Coordinator = 1,
    Candidate = 2,
    Interviewer = 3,
    Auditor = 4,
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
    Proposed = 1,
    Applied = 2,
    Declined = 3,
    Expired = 4,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RescheduleInput {
    pub tenant: BytesN<32>,
    pub interview: BytesN<32>,
    pub proposal: BytesN<32>,
    pub new_start: u64,
    pub reason_code: u32,
    pub reason_hash: BytesN<32>,
    pub conflict_hash: BytesN<32>,
    pub access_hash: BytesN<32>,
    pub calendar_hash: BytesN<32>,
    pub notice_hash: BytesN<32>,
    pub expires_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reschedule {
    pub tenant: BytesN<32>,
    pub interview: BytesN<32>,
    pub proposal: BytesN<32>,
    pub proposer: Address,
    pub proposer_role: u32,
    pub new_start: u64,
    pub reason_code: u32,
    pub reason_hash: BytesN<32>,
    pub conflict_hash: BytesN<32>,
    pub access_hash: BytesN<32>,
    pub calendar_hash: BytesN<32>,
    pub notice_hash: BytesN<32>,
    pub state: State,
    pub decision_hash: BytesN<32>,
    pub created_at: u64,
    pub decided_at: u64,
    pub expires_at: u64,
    pub version: u32,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Grant(Address, BytesN<32>, Role),
    Proposal(BytesN<32>, BytesN<32>, BytesN<32>),
    Open(BytesN<32>, BytesN<32>),
    Changes(BytesN<32>, BytesN<32>),
    Deployment(BytesN<32>, BytesN<32>, Address),
}

#[contract]
pub struct CareerInterviewRescheduling;

#[contractimpl]
impl CareerInterviewRescheduling {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .extend_ttl(MIN_TTL, MAX_TTL);
        env.events().publish((symbol_short!("RSINIT"),), (admin, VERSION));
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
            &Grant {
                active,
                expires_at: if active { expires_at } else { 0 },
            },
        );
        Self::extend(&env, &key);
        env.events()
            .publish((symbol_short!("RSROLE"),), (tenant, account, role as u32, active));
        Ok(())
    }

    /// Propose a new slot. Only a hash commitment to the private reason and
    /// the off-chain conflict/access/calendar checks is stored on-chain.
    pub fn propose(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        input: RescheduleInput,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        let role = Self::require_any(&env, &caller, &tenant, &[
            Role::Coordinator,
            Role::Candidate,
            Role::Interviewer,
        ])?;
        if input.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        let now = env.ledger().timestamp();
        if input.new_start <= now + MIN_NOTICE
            || input.expires_at <= now
            || input.expires_at > input.new_start
            || input.expires_at > now + MAX_WINDOW
        {
            return Err(ContractError::InvalidInput);
        }
        let key = DataKey::Proposal(tenant.clone(), input.interview.clone(), input.proposal.clone());
        if let Some(existing) = env.storage().persistent().get::<_, Reschedule>(&key) {
            // Retry: identical id and payload is a no-op; reuse for a different
            // payload or actor is rejected.
            if existing.proposer == caller && existing.new_start == input.new_start
                && existing.reason_code == input.reason_code
                && existing.reason_hash == input.reason_hash
                && existing.conflict_hash == input.conflict_hash
                && existing.access_hash == input.access_hash
                && existing.calendar_hash == input.calendar_hash
                && existing.notice_hash == input.notice_hash
                && existing.expires_at == input.expires_at
            {
                return Ok(existing.version);
            }
            return Err(ContractError::AlreadyExists);
        }
        if env.storage().persistent().has(&DataKey::Open(tenant.clone(), input.interview.clone())) {
            return Err(ContractError::LimitReached);
        }
        let record = Reschedule {
            tenant: tenant.clone(),
            interview: input.interview.clone(),
            proposal: input.proposal.clone(),
            proposer: caller.clone(),
            proposer_role: role as u32,
            new_start: input.new_start,
            reason_code: input.reason_code,
            reason_hash: input.reason_hash,
            conflict_hash: input.conflict_hash,
            access_hash: input.access_hash,
            calendar_hash: input.calendar_hash,
            notice_hash: input.notice_hash,
            state: State::Proposed,
            decision_hash: BytesN::from_array(&env, &[0u8; 32]),
            created_at: now,
            decided_at: 0,
            expires_at: input.expires_at,
            version: 1,
        };
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().set(
            &DataKey::Open(tenant.clone(), input.interview.clone()),
            &input.proposal,
        );
        env.storage().persistent().set(
            &DataKey::Deployment(tenant.clone(), input.interview.clone(), caller),
            &input.proposal,
        );
        env.events().publish(
            (symbol_short!("RSPROP"),),
            (tenant, input.interview, input.proposal, input.reason_code, input.new_start, 1u32),
        );
        Ok(1)
    }

    /// The counterparty approves; a party cannot approve their own proposal.
    pub fn approve(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        proposal: BytesN<32>,
        version: u32,
        decision_hash: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer])?;
        let key = DataKey::Proposal(tenant.clone(), interview.clone(), proposal.clone());
        let mut record: Reschedule = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        if record.state == State::Applied {
            if record.decision_hash == decision_hash {
                return Ok(record.version);
            }
            return Err(ContractError::InvalidTransition);
        }
        if record.state != State::Proposed {
            return Err(ContractError::InvalidTransition);
        }
        if record.version != version {
            return Err(ContractError::Stale);
        }
        if caller == record.proposer {
            return Err(ContractError::Unauthorized);
        }
        let now = env.ledger().timestamp();
        if now >= record.expires_at || now >= record.new_start {
            return Err(ContractError::Expired);
        }
        let changes: u32 = env.storage().persistent().get(&DataKey::Changes(tenant.clone(), interview.clone())).unwrap_or(0);
        if changes >= MAX_CHANGES {
            return Err(ContractError::LimitReached);
        }
        record.state = State::Applied;
        record.decision_hash = decision_hash;
        record.decided_at = now;
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().set(&DataKey::Changes(tenant.clone(), interview.clone()), &(changes + 1));
        env.storage().persistent().remove(&DataKey::Open(tenant.clone(), interview.clone()));
        env.events().publish(
            (symbol_short!("RSCHED"),),
            (tenant, interview, proposal, record.reason_code, record.new_start, record.version),
        );
        Ok(record.version)
    }

    pub fn decline(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        proposal: BytesN<32>,
        version: u32,
        decision_hash: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer])?;
        let key = DataKey::Proposal(tenant.clone(), interview.clone(), proposal.clone());
        let mut record: Reschedule = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant || caller == record.proposer {
            return Err(ContractError::Unauthorized);
        }
        if record.state == State::Declined && record.decision_hash == decision_hash {
            return Ok(record.version);
        }
        if record.state != State::Proposed || record.version != version {
            return Err(ContractError::Stale);
        }
        if env.ledger().timestamp() >= record.expires_at {
            return Err(ContractError::Expired);
        }
        record.state = State::Declined;
        record.decision_hash = decision_hash;
        record.decided_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().remove(&DataKey::Open(tenant.clone(), interview.clone()));
        env.events().publish(
            (symbol_short!("RSDECL"),),
            (tenant, interview, proposal, record.reason_code, record.version),
        );
        Ok(record.version)
    }

    /// Anyone scoped to the tenant can finalize an expired proposal; retry-safe.
    pub fn expire(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        proposal: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer, Role::Auditor])?;
        let key = DataKey::Proposal(tenant.clone(), interview.clone(), proposal.clone());
        let mut record: Reschedule = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        if record.state == State::Expired {
            return Ok(record.version);
        }
        if record.state != State::Proposed {
            return Err(ContractError::InvalidTransition);
        }
        if env.ledger().timestamp() < record.expires_at {
            return Err(ContractError::InvalidInput);
        }
        record.state = State::Expired;
        record.decided_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().remove(&DataKey::Open(tenant.clone(), interview.clone()));
        env.events().publish((symbol_short!("RSEXP"),), (tenant, interview, proposal, record.version));
        Ok(record.version)
    }

    pub fn get(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        proposal: BytesN<32>,
    ) -> Result<Reschedule, ContractError> {
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer, Role::Auditor])?;
        env.storage().persistent().get(&DataKey::Proposal(tenant, interview, proposal)).ok_or(ContractError::NotFound)
    }

    pub fn open_for(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
    ) -> Result<Option<BytesN<32>>, ContractError> {
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer, Role::Auditor])?;
        Ok(env.storage().persistent().get(&DataKey::Open(tenant, interview)))
    }
}

impl CareerInterviewRescheduling {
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

    /// Deny by default: only an active, unexpired grant for this exact tenant.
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
