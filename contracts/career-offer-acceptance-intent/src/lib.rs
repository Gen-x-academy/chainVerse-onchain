#![no_std]
// CAREER-085: Record offer acceptance intent.
// Privacy-minimized: binds acceptance to terms hash/version + authenticated candidate identity + nonce.
// No private candidate/offer content stored on-chain.
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    InvalidState = 5,
    VersionConflict = 6,
    RequestConflict = 7,
    Expired = 8,
    NonceUsed = 9,
    InvalidInput = 10,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcceptanceState {
    Recorded = 1,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AcceptanceIntent {
    pub tenant_id: BytesN<32>,
    pub offer_id: BytesN<32>,
    pub candidate: Address,
    pub terms_hash: BytesN<32>,
    pub terms_version: u32,
    pub nonce: BytesN<32>,
    pub expires_at: u64,
    pub accepted_at: u64,
    pub state: AcceptanceState,
    pub request_id: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestMarker {
    pub request_hash: BytesN<32>,
    pub nonce: BytesN<32>,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    CandidateRole(BytesN<32>, Address), // tenant-scoped candidate allow/registration
    Acceptance(BytesN<32>, BytesN<32>), // (tenant, offer)
    Request(BytesN<32>, BytesN<32>, BytesN<32>), // (tenant, offer, request_id)
    Nonce(BytesN<32>, BytesN<32>, BytesN<32>), // (tenant, offer, nonce) replay guard
}

#[contract]
pub struct CareerOfferAcceptanceIntentContract;

#[contractimpl]
impl CareerOfferAcceptanceIntentContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    /// Admin registers a candidate identity for a tenant (deny-by-default boundary).
    pub fn grant_candidate(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        candidate: Address,
    ) -> Result<(), ContractError> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::NotInitialized)?;
        if stored != admin { return Err(ContractError::Unauthorized); }
        let key = DataKey::CandidateRole(tenant_id.clone(), candidate.clone());
        env.storage().persistent().set(&key, &true);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("cand"), symbol_short!("grant")), (tenant_id, candidate));
        Ok(())
    }

    /// Candidate records explicit acceptance intent bound to exact terms hash/version, nonce, expiry.
    /// Authenticated action (`candidate.require_auth`) + nonce + request marker provide replay resistance.
    pub fn record_acceptance(
        env: Env,
        candidate: Address,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
        terms_hash: BytesN<32>,
        terms_version: u32,
        nonce: BytesN<32>,
        expires_at: u64,
        request_id: BytesN<32>,
        request_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        candidate.require_auth();
        if terms_version == 0 { return Err(ContractError::InvalidInput); }
        let allowed: bool = env.storage().persistent().get(&DataKey::CandidateRole(tenant_id.clone(), candidate.clone())).unwrap_or(false);
        if !allowed { return Err(ContractError::Unauthorized); }

        let now = env.ledger().timestamp();
        if expires_at <= now { return Err(ContractError::Expired); }

        let req_key = DataKey::Request(tenant_id.clone(), offer_id.clone(), request_id.clone());
        if let Some(marker) = env.storage().persistent().get::<_, RequestMarker>(&req_key) {
            if marker.request_hash == request_hash && marker.nonce == nonce {
                return Ok(()); // idempotent replay
            }
            return Err(ContractError::RequestConflict);
        }

        let nonce_key = DataKey::Nonce(tenant_id.clone(), offer_id.clone(), nonce.clone());
        if env.storage().persistent().has(&nonce_key) {
            return Err(ContractError::NonceUsed);
        }

        let acc_key = DataKey::Acceptance(tenant_id.clone(), offer_id.clone());
        if let Some(existing) = env.storage().persistent().get::<_, AcceptanceIntent>(&acc_key) {
            // Only same candidate + same exact terms + same nonce is allowed as idempotent (handled above by request).
            // Any other attempt to overwrite is rejected.
            let _ = existing;
            return Err(ContractError::InvalidState);
        }

        let intent = AcceptanceIntent {
            tenant_id: tenant_id.clone(),
            offer_id: offer_id.clone(),
            candidate: candidate.clone(),
            terms_hash: terms_hash.clone(),
            terms_version,
            nonce: nonce.clone(),
            expires_at,
            accepted_at: now,
            state: AcceptanceState::Recorded,
            request_id: request_id.clone(),
        };
        env.storage().persistent().set(&acc_key, &intent);
        env.storage().persistent().extend_ttl(&acc_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.storage().persistent().set(&nonce_key, &true);
        env.storage().persistent().extend_ttl(&nonce_key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        let marker = RequestMarker { request_hash, nonce };
        env.storage().persistent().set(&req_key, &marker);
        env.storage().persistent().extend_ttl(&req_key, RECORD_MIN_TTL, RECORD_MAX_TTL);

        env.events().publish(
            (symbol_short!("accept"), symbol_short!("record")),
            (tenant_id, offer_id, candidate, terms_hash, terms_version, expires_at),
        );
        Ok(())
    }

    pub fn get_acceptance(
        env: Env,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
    ) -> Result<AcceptanceIntent, ContractError> {
        env.storage().persistent().get(&DataKey::Acceptance(tenant_id, offer_id)).ok_or(ContractError::NotFound)
    }
}

#[cfg(test)]
mod tests;
