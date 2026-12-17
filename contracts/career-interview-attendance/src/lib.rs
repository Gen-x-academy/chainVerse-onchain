#![no_std]
#[cfg(test)]
mod tests;

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const VERSION: u32 = 1;
const MIN_TTL: u32 = 3_110_400;
const MAX_TTL: u32 = 6_220_800;
const MIN_NOTICE: u64 = 86_400;
const MAX_WINDOW: u64 = 2_592_000;
const MAX_INCIDENTS: u32 = 32;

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
pub enum Kind {
    Cancellation = 1,
    NoShow = 2,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Reported = 1,
    Finalized = 2,
    Expired = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IncidentInput {
    pub tenant: BytesN<32>,
    pub interview: BytesN<32>,
    pub incident: BytesN<32>,
    pub kind: Kind,
    pub scheduled_start: u64,
    pub reason_code: u32,
    pub reason_hash: BytesN<32>,
    pub notice_hash: BytesN<32>,
    pub attendance_hash: BytesN<32>,
    pub escalation_code: u32,
    pub expires_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Incident {
    pub tenant: BytesN<32>,
    pub interview: BytesN<32>,
    pub incident: BytesN<32>,
    pub kind: Kind,
    pub actor: Address,
    pub actor_role: u32,
    pub scheduled_start: u64,
    pub reason_code: u32,
    pub reason_hash: BytesN<32>,
    pub notice_hash: BytesN<32>,
    pub attendance_hash: BytesN<32>,
    pub escalation_code: u32,
    pub reschedule_eligible: bool,
    pub state: State,
    pub decision_hash: BytesN<32>,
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
    Incident(BytesN<32>, BytesN<32>, BytesN<32>),
    Count(BytesN<32>, BytesN<32>),
}

#[contract]
pub struct CareerInterviewAttendance;

#[contractimpl]
impl CareerInterviewAttendance {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(MIN_TTL, MAX_TTL);
        env.events().publish((symbol_short!("ATTINIT"),), (admin, VERSION));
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
        env.events().publish((symbol_short!("ATTROLE"),), (tenant, account, role as u32, active));
        Ok(())
    }

    /// Record a cancellation or a no-show. Only neutral codes and commitments
    /// are stored; explanations and attendance evidence stay off-chain.
    pub fn report(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        input: IncidentInput,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        let role = Self::require_any(&env, &caller, &tenant, &[
            Role::Coordinator, Role::Candidate, Role::Interviewer,
        ])?;
        if input.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        let now = env.ledger().timestamp();
        if input.expires_at <= now || input.expires_at > now + MAX_WINDOW {
            return Err(ContractError::InvalidInput);
        }
        match input.kind {
            Kind::Cancellation => {
                if input.scheduled_start <= now {
                    return Err(ContractError::InvalidTransition);
                }
                if input.attendance_hash == BytesN::from_array(&env, &[0u8; 32]) {
                    return Err(ContractError::InvalidInput);
                }
            }
            Kind::NoShow => {
                if input.scheduled_start > now {
                    return Err(ContractError::InvalidTransition);
                }
            }
        }
        let key = DataKey::Incident(tenant.clone(), input.interview.clone(), input.incident.clone());
        if let Some(existing) = env.storage().persistent().get::<_, Incident>(&key) {
            if existing.actor == caller && existing.kind == input.kind
                && existing.scheduled_start == input.scheduled_start
                && existing.reason_code == input.reason_code
                && existing.reason_hash == input.reason_hash
                && existing.notice_hash == input.notice_hash
                && existing.attendance_hash == input.attendance_hash
                && existing.escalation_code == input.escalation_code
            {
                return Ok(existing.version);
            }
            return Err(ContractError::AlreadyExists);
        }
        let count: u32 = env.storage().persistent().get(&DataKey::Count(tenant.clone(), input.interview.clone())).unwrap_or(0);
        if count >= MAX_INCIDENTS {
            return Err(ContractError::LimitReached);
        }
        let eligible = input.kind == Kind::Cancellation && input.scheduled_start >= now + MIN_NOTICE;
        let record = Incident {
            tenant: tenant.clone(),
            interview: input.interview.clone(),
            incident: input.incident.clone(),
            kind: input.kind,
            actor: caller.clone(),
            actor_role: role as u32,
            scheduled_start: input.scheduled_start,
            reason_code: input.reason_code,
            reason_hash: input.reason_hash,
            notice_hash: input.notice_hash,
            attendance_hash: input.attendance_hash,
            escalation_code: input.escalation_code,
            reschedule_eligible: eligible,
            state: State::Reported,
            decision_hash: BytesN::from_array(&env, &[0u8; 32]),
            created_at: now,
            updated_at: now,
            expires_at: input.expires_at,
            version: 1,
        };
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.storage().persistent().set(&DataKey::Count(tenant.clone(), input.interview.clone()), &(count + 1));
        let topic = if input.kind == Kind::Cancellation { symbol_short!("ATTCAN") } else { symbol_short!("ATTNOS") };
        env.events().publish(
            (topic,),
            (tenant, input.interview, input.incident, input.reason_code, input.escalation_code, eligible, 1u32),
        );
        Ok(1)
    }

    /// Coordinator finalizes an incident; the reporter cannot finalize their
    /// own report. Replays are no-ops and stale versions are rejected.
    pub fn finalize(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        incident: BytesN<32>,
        version: u32,
        decision_hash: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator])?;
        let key = DataKey::Incident(tenant.clone(), interview.clone(), incident.clone());
        let mut record: Incident = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        if record.state == State::Finalized && record.decision_hash == decision_hash {
            return Ok(record.version);
        }
        if record.state != State::Reported || record.version != version {
            return Err(ContractError::Stale);
        }
        if caller == record.actor {
            return Err(ContractError::Unauthorized);
        }
        if env.ledger().timestamp() >= record.expires_at {
            return Err(ContractError::Expired);
        }
        record.state = State::Finalized;
        record.decision_hash = decision_hash;
        record.updated_at = env.ledger().timestamp();
        record.version = record.version + 1;
        env.storage().persistent().set(&key, &record);
        Self::extend(&env, &key);
        env.events().publish(
            (symbol_short!("ATTFIN"),),
            (tenant, interview, incident, record.reason_code, record.version),
        );
        Ok(record.version)
    }

    pub fn expire(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        incident: BytesN<32>,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer, Role::Auditor])?;
        let key = DataKey::Incident(tenant.clone(), interview.clone(), incident.clone());
        let mut record: Incident = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if record.tenant != tenant {
            return Err(ContractError::TenantMismatch);
        }
        if record.state == State::Expired {
            return Ok(record.version);
        }
        if record.state != State::Reported {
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
        env.events().publish((symbol_short!("ATTEXP"),), (tenant, interview, incident, record.version));
        Ok(record.version)
    }

    pub fn get(
        env: Env,
        caller: Address,
        tenant: BytesN<32>,
        interview: BytesN<32>,
        incident: BytesN<32>,
    ) -> Result<Incident, ContractError> {
        Self::require_any(&env, &caller, &tenant, &[Role::Coordinator, Role::Candidate, Role::Interviewer, Role::Auditor])?;
        env.storage().persistent().get(&DataKey::Incident(tenant, interview, incident)).ok_or(ContractError::NotFound)
    }
}

impl CareerInterviewAttendance {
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
