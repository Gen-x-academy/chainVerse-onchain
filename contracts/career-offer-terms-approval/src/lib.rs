#![no_std]
// CAREER-084: Version and approve offer terms.
// Privacy-minimized: stores only hashes/IDs/metadata; no private offer content.
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;
// Required approval roles bitmask: Hiring=1, Compensation=2, Finance=4, Legal=8, Executive=16
const ALL_APPROVALS_MASK: u32 = 0b1_1111;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    WrongTenant = 4,
    NotFound = 5,
    InvalidState = 6,
    VersionConflict = 7,
    RequestConflict = 8,
    InvalidInput = 9,
    MissingApprovals = 10,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Admin = 0,
    Hiring = 1,
    Compensation = 2,
    Finance = 3,
    Legal = 4,
    Executive = 5,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TermsState {
    Draft = 1,
    PendingApproval = 2,
    Approved = 3,
    Superseded = 4,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferTerms {
    pub tenant_id: BytesN<32>,
    pub offer_id: BytesN<32>,
    pub version: u32,
    pub terms_hash: BytesN<32>, // hash of off-chain terms document; no private content on-chain
    pub state: TermsState,
    pub required_mask: u32,
    pub approvals_mask: u32,
    pub created_by: Address,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_actor: Address,
    pub reason_hash: BytesN<32>, // hash of off-chain reason/context
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestMarker {
    pub base_version: u32,
    pub target_version: u32,
    pub request_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Role(BytesN<32>, Address, Role),
    Terms(BytesN<32>, BytesN<32>), // (tenant, offer)
    Request(BytesN<32>, BytesN<32>, BytesN<32>), // (tenant, offer, request_id)
}

fn role_bit(role: Role) -> u32 {
    match role {
        Role::Hiring => 1,
        Role::Compensation => 2,
        Role::Finance => 4,
        Role::Legal => 8,
        Role::Executive => 16,
        Role::Admin => 0,
    }
}

fn is_approval_role(role: Role) -> bool {
    matches!(
        role,
        Role::Hiring | Role::Compensation | Role::Finance | Role::Legal | Role::Executive
    )
}

#[contract]
pub struct CareerOfferTermsApprovalContract;

#[contractimpl]
impl CareerOfferTermsApprovalContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn grant_role(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        actor: Address,
        role: Role,
    ) -> Result<(), ContractError> {
        admin.require_auth();
        Self::require_admin(&env, &admin)?;
        env.storage()
            .persistent()
            .set(&DataKey::Role(tenant_id.clone(), actor.clone(), role), &true);
        env.storage()
            .persistent()
            .extend_ttl(&DataKey::Role(tenant_id.clone(), actor.clone(), role), RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish(
            (symbol_short!("role"), symbol_short!("grant")),
            (tenant_id, actor, role as u32),
        );
        Ok(())
    }

    /// Create or materially revise offer terms. Material change bumps version and resets approvals.
    pub fn submit_terms(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
        terms_hash: BytesN<32>,
        reason_hash: BytesN<32>,
        request_id: BytesN<32>,
        request_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<u32, ContractError> {
        actor.require_auth();
        Self::require_any_approval_role(&env, &tenant_id, &actor)?;
        let key = DataKey::Terms(tenant_id.clone(), offer_id.clone());
        let now = env.ledger().timestamp();
        let req_key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<_, RequestMarker>(&req_key) {
            if marker.base_version == expected_version && marker.request_hash == request_hash {
                return Ok(marker.target_version); // idempotent replay
            }
            return Err(ContractError::RequestConflict);
        }
        let existing_opt = env.storage().persistent().get::<_, OfferTerms>(&key);
        let (new_version, created_by) = if let Some(existing) = existing_opt {
            if existing.tenant_id != tenant_id { return Err(ContractError::WrongTenant); }
            if existing.version != expected_version { return Err(ContractError::VersionConflict); }
            if existing.state != TermsState::PendingApproval && existing.state != TermsState::Approved {
                return Err(ContractError::InvalidState);
            }
            (existing.version + 1, existing.created_by)
        } else {
            if expected_version != 0 { return Err(ContractError::VersionConflict); }
            (1u32, actor.clone())
        };

        let terms = OfferTerms {
            tenant_id: tenant_id.clone(),
            offer_id: offer_id.clone(),
            version: new_version,
            terms_hash: terms_hash.clone(),
            state: TermsState::PendingApproval,
            required_mask: ALL_APPROVALS_MASK,
            approvals_mask: 0,
            created_by,
            created_at: now,
            updated_at: now,
            last_actor: actor.clone(),
            reason_hash,
        };
        env.storage().persistent().set(&key, &terms);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        let marker = RequestMarker { base_version: expected_version, target_version: new_version, request_hash: request_hash.clone() };
        env.storage().persistent().set(&req_key, &marker);
        env.storage().persistent().extend_ttl(&req_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish(
            (symbol_short!("terms"), symbol_short!("submit")),
            (tenant_id, offer_id, new_version, terms_hash, actor),
        );
        Ok(new_version)
    }

    /// Record a role approval for the current pending version. Same actor/role is idempotent per version.
    pub fn approve_terms(
        env: Env,
        actor: Address,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
        role: Role,
        request_id: BytesN<32>,
        request_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<u32, ContractError> {
        actor.require_auth();
        if !is_approval_role(role) {
            return Err(ContractError::InvalidInput);
        }
        Self::require_role(&env, &tenant_id, &actor, role)?;
        let key = DataKey::Terms(tenant_id.clone(), offer_id.clone());
        let mut terms: OfferTerms = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
        if terms.tenant_id != tenant_id {
            return Err(ContractError::WrongTenant);
        }
        if terms.state != TermsState::PendingApproval {
            return Err(ContractError::InvalidState);
        }
        if terms.version != expected_version {
            return Err(ContractError::VersionConflict);
        }
        let req_key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<_, RequestMarker>(&req_key) {
            if marker.base_version == expected_version && marker.request_hash == request_hash {
                return Ok(terms.approvals_mask); // idempotent replay
            }
            return Err(ContractError::RequestConflict);
        }
        let bit = role_bit(role);
        let new_mask = terms.approvals_mask | bit;
        terms.approvals_mask = new_mask;
        terms.updated_at = env.ledger().timestamp();
        terms.last_actor = actor.clone();
        if (terms.approvals_mask & terms.required_mask) == terms.required_mask {
            terms.state = TermsState::Approved;
        }
        let approvals_mask = terms.approvals_mask;
        let state = terms.state;
        env.storage().persistent().set(&key, &terms);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        let marker = RequestMarker { base_version: expected_version, target_version: expected_version, request_hash: request_hash.clone() };
        env.storage().persistent().set(&req_key, &marker);
        env.storage().persistent().extend_ttl(&req_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish(
            (symbol_short!("terms"), symbol_short!("approve")),
            (tenant_id, offer_id, expected_version, role as u32, approvals_mask, state as u32, actor),
        );
        Ok(approvals_mask)
    }

    pub fn get_terms(
        env: Env,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
    ) -> Result<OfferTerms, ContractError> {
        env.storage()
            .persistent()
            .get(&DataKey::Terms(tenant_id, offer_id))
            .ok_or(ContractError::NotFound)
    }

    fn require_admin(env: &Env, admin: &Address) -> Result<(), ContractError> {
        let stored: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(ContractError::NotInitialized)?;
        if stored != *admin {
            return Err(ContractError::Unauthorized);
        }
        Ok(())
    }

    fn require_role(
        env: &Env,
        tenant_id: &BytesN<32>,
        actor: &Address,
        role: Role,
    ) -> Result<(), ContractError> {
        let ok: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Role(tenant_id.clone(), actor.clone(), role))
            .unwrap_or(false);
        if !ok {
            return Err(ContractError::Unauthorized);
        }
        Ok(())
    }

    fn require_any_approval_role(
        env: &Env,
        tenant_id: &BytesN<32>,
        actor: &Address,
    ) -> Result<(), ContractError> {
        for role in [Role::Hiring, Role::Compensation, Role::Finance, Role::Legal, Role::Executive] {
            if env
                .storage()
                .persistent()
                .get::<_, bool>(&DataKey::Role(tenant_id.clone(), actor.clone(), role))
                .unwrap_or(false)
            {
                return Ok(());
            }
        }
        Err(ContractError::Unauthorized)
    }

}

#[cfg(test)]
mod tests;
