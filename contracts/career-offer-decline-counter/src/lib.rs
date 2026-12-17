#![no_std]
// CAREER-086: Support offer decline and counterproposal.
// Privacy-minimized, append-only history: stores hashes/IDs/status/deadlines only.
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;
const MAX_ENTRIES_PER_OFFER: u32 = 200;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    InvalidState = 5,
    RequestConflict = 6,
    InvalidInput = 7,
    CapacityExceeded = 8,
    Expired = 9,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role { Employer = 1, Candidate = 2 }

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind { Decline = 1, CounterProposal = 2, Response = 3 }

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome { Pending = 1, Declined = 2, Countered = 3, Accepted = 4, Rejected = 5, Expired = 6 }

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Visibility { EmployerCandidateOnly = 1 }

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferEntry {
    pub tenant_id: BytesN<32>,
    pub offer_id: BytesN<32>,
    pub entry_id: BytesN<32>,
    pub kind: EntryKind,
    pub actor_role: Role,
    pub actor: Address,
    pub terms_hash: BytesN<32>,    // hash of offer/counter terms; no private content
    pub reason_hash: BytesN<32>,   // hash of off-chain reason
    pub ref_entry_id: BytesN<32>,  // linked counterproposal for responses, or zero
    pub deadline: u64,             // 0 when none
    pub visibility: Visibility,
    pub outcome: Outcome,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestMarker { pub request_hash: BytesN<32> }

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Role(BytesN<32>, Address, Role),
    Entry(BytesN<32>, BytesN<32>, BytesN<32>), // tenant, offer, entry_id
    Count(BytesN<32>, BytesN<32>),              // tenant, offer
    Request(BytesN<32>, BytesN<32>, BytesN<32>), // tenant, offer, request_id
    Resolved(BytesN<32>, BytesN<32>, BytesN<32>), // tenant, offer, counter_entry_id
}

#[contract]
pub struct CareerOfferDeclineCounterContract;

#[contractimpl]
impl CareerOfferDeclineCounterContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) { return Err(ContractError::AlreadyInitialized); }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn grant_role(env: Env, admin: Address, tenant_id: BytesN<32>, actor: Address, role: Role) -> Result<(), ContractError> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::NotInitialized)?;
        if stored != admin { return Err(ContractError::Unauthorized); }
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        env.storage().persistent().set(&key, &true);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    /// Record a decline. Append-only; does not overwrite history.
    pub fn record_decline(
        env: Env, actor: Address, tenant_id: BytesN<32>, offer_id: BytesN<32>, entry_id: BytesN<32>,
        role: Role, terms_hash: BytesN<32>, reason_hash: BytesN<32>, request_id: BytesN<32>, request_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        Self::require_role(&env, &tenant_id, &actor, role)?;
        Self::ensure_request(&env, &tenant_id, &offer_id, &request_id, &request_hash)?;
        let entry = OfferEntry {
            tenant_id: tenant_id.clone(), offer_id: offer_id.clone(), entry_id: entry_id.clone(),
            kind: EntryKind::Decline, actor_role: role, actor: actor.clone(),
            terms_hash, reason_hash, ref_entry_id: BytesN::from_array(&env, &[0u8;32]),
            deadline: 0, visibility: Visibility::EmployerCandidateOnly, outcome: Outcome::Declined,
            created_at: env.ledger().timestamp(),
        };
        Self::append_entry(&env, &tenant_id, &offer_id, &entry_id, &entry)?;
        Self::commit_request(&env, &tenant_id, &offer_id, &request_id, &request_hash);
        env.events().publish((symbol_short!("offer"), symbol_short!("decline")), (tenant_id, offer_id, entry_id, actor, role as u32));
        Ok(())
    }

    /// Record a versioned counterproposal. Append-only.
    pub fn record_counterproposal(
        env: Env, actor: Address, tenant_id: BytesN<32>, offer_id: BytesN<32>, entry_id: BytesN<32>,
        role: Role, terms_hash: BytesN<32>, reason_hash: BytesN<32>, deadline: u64,
        request_id: BytesN<32>, request_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        Self::require_role(&env, &tenant_id, &actor, role)?;
        if deadline != 0 && deadline <= env.ledger().timestamp() { return Err(ContractError::InvalidInput); }
        Self::ensure_request(&env, &tenant_id, &offer_id, &request_id, &request_hash)?;
        let entry = OfferEntry {
            tenant_id: tenant_id.clone(), offer_id: offer_id.clone(), entry_id: entry_id.clone(),
            kind: EntryKind::CounterProposal, actor_role: role, actor: actor.clone(),
            terms_hash, reason_hash, ref_entry_id: BytesN::from_array(&env, &[0u8;32]),
            deadline, visibility: Visibility::EmployerCandidateOnly, outcome: Outcome::Pending,
            created_at: env.ledger().timestamp(),
        };
        Self::append_entry(&env, &tenant_id, &offer_id, &entry_id, &entry)?;
        Self::commit_request(&env, &tenant_id, &offer_id, &request_id, &request_hash);
        env.events().publish((symbol_short!("offer"), symbol_short!("counter")), (tenant_id, offer_id, entry_id, actor, role as u32, deadline));
        Ok(())
    }

    /// Record a response to a counterproposal. Append-only; links to counter entry.
    pub fn record_response(
        env: Env, actor: Address, tenant_id: BytesN<32>, offer_id: BytesN<32>, entry_id: BytesN<32>,
        role: Role, counter_entry_id: BytesN<32>, outcome: Outcome, reason_hash: BytesN<32>,
        request_id: BytesN<32>, request_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        actor.require_auth();
        Self::require_role(&env, &tenant_id, &actor, role)?;
        match outcome { Outcome::Accepted | Outcome::Rejected | Outcome::Declined | Outcome::Expired => {}, _ => return Err(ContractError::InvalidInput) }
        let counter_key = DataKey::Entry(tenant_id.clone(), offer_id.clone(), counter_entry_id.clone());
        let counter: OfferEntry = env.storage().persistent().get(&counter_key).ok_or(ContractError::NotFound)?;
        if counter.kind != EntryKind::CounterProposal { return Err(ContractError::InvalidState); }
        let resolved_key = DataKey::Resolved(tenant_id.clone(), offer_id.clone(), counter_entry_id.clone());
        if env.storage().persistent().has(&resolved_key) { return Err(ContractError::InvalidState); }
        if counter.deadline != 0 && outcome != Outcome::Expired && env.ledger().timestamp() > counter.deadline {
            return Err(ContractError::Expired);
        }
        Self::ensure_request(&env, &tenant_id, &offer_id, &request_id, &request_hash)?;
        let entry = OfferEntry {
            tenant_id: tenant_id.clone(), offer_id: offer_id.clone(), entry_id: entry_id.clone(),
            kind: EntryKind::Response, actor_role: role, actor: actor.clone(),
            terms_hash: counter.terms_hash.clone(), reason_hash, ref_entry_id: counter_entry_id.clone(),
            deadline: 0, visibility: Visibility::EmployerCandidateOnly, outcome,
            created_at: env.ledger().timestamp(),
        };
        Self::append_entry(&env, &tenant_id, &offer_id, &entry_id, &entry)?;
        // Mark resolved via separate marker (append-only history preserved; counter entry not overwritten).
        env.storage().persistent().set(&resolved_key, &outcome);
        env.storage().persistent().extend_ttl(&resolved_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Self::commit_request(&env, &tenant_id, &offer_id, &request_id, &request_hash);
        env.events().publish((symbol_short!("offer"), symbol_short!("respond")), (tenant_id, offer_id, entry_id, counter_entry_id, outcome as u32, actor));
        Ok(())
    }

    pub fn get_entry(env: Env, tenant_id: BytesN<32>, offer_id: BytesN<32>, entry_id: BytesN<32>) -> Result<OfferEntry, ContractError> {
        env.storage().persistent().get(&DataKey::Entry(tenant_id, offer_id, entry_id)).ok_or(ContractError::NotFound)
    }

    pub fn count_entries(env: Env, tenant_id: BytesN<32>, offer_id: BytesN<32>) -> u32 {
        env.storage().persistent().get(&DataKey::Count(tenant_id, offer_id)).unwrap_or(0)
    }

    fn require_role(env: &Env, tenant_id: &BytesN<32>, actor: &Address, role: Role) -> Result<(), ContractError> {
        let ok: bool = env.storage().persistent().get(&DataKey::Role(tenant_id.clone(), actor.clone(), role)).unwrap_or(false);
        if !ok { return Err(ContractError::Unauthorized); }
        Ok(())
    }

    fn ensure_request(env: &Env, tenant_id: &BytesN<32>, offer_id: &BytesN<32>, request_id: &BytesN<32>, request_hash: &BytesN<32>) -> Result<(), ContractError> {
        let key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(m) = env.storage().persistent().get::<_, RequestMarker>(&key) {
            if m.request_hash == *request_hash { return Ok(()); }
            return Err(ContractError::RequestConflict);
        }
        Ok(())
    }

    fn commit_request(env: &Env, tenant_id: &BytesN<32>, offer_id: &BytesN<32>, request_id: &BytesN<32>, request_hash: &BytesN<32>) {
        let key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        env.storage().persistent().set(&key, &RequestMarker { request_hash: request_hash.clone() });
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
    }

    fn append_entry(env: &Env, tenant_id: &BytesN<32>, offer_id: &BytesN<32>, entry_id: &BytesN<32>, entry: &OfferEntry) -> Result<(), ContractError> {
        let key = DataKey::Entry(tenant_id.clone(), offer_id.clone(), entry_id.clone());
        if env.storage().persistent().has(&key) { return Err(ContractError::InvalidState); }
        let count_key = DataKey::Count(tenant_id.clone(), offer_id.clone());
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        if count >= MAX_ENTRIES_PER_OFFER { return Err(ContractError::CapacityExceeded); }
        env.storage().persistent().set(&key, entry);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.storage().persistent().set(&count_key, &(count + 1));
        env.storage().persistent().extend_ttl(&count_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
