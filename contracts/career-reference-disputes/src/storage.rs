//! Storage key construction and typed accessors.
//!
//! All keys are `contracttype` enums so they never collide on the ledger.
//! Storage layout is intentional and must be migrated explicitly if changed.

use soroban_sdk::{contracttype, Address, BytesN, Env};

use crate::errors::ContractError;
use crate::types::{DisputeRecord, EvidenceRef, RemedyRecord, RoleCode};

// ── Storage TTL constants ─────────────────────────────────────────────────────
const INSTANCE_MIN_TTL: u32 = 3_110_400;
const INSTANCE_MAX_TTL: u32 = 6_220_800;

// ── Key enum ─────────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// Singleton admin address (global).
    GlobalAdmin,
    /// Singleton initialized flag.
    Initialized,
    /// Per-tenant-dispute record.
    Dispute(BytesN<32>, BytesN<32>),
    /// Per-tenant-dispute-nonce remedy authorization.
    Remedy(BytesN<32>, BytesN<32>, u32),
    /// Per-tenant-address-role grant.
    Role(BytesN<32>, Address, u32),
    /// Per-tenant-dispute evidence reference by content hash.
    EvidenceRef(BytesN<32>, BytesN<32>, BytesN<32>),
    /// Per-tenant-dispute evidence reference count.
    EvidenceCount(BytesN<32>, BytesN<32>),
}

// ── Key constructors ──────────────────────────────────────────────────────────

pub fn dispute_key(tenant_id: &BytesN<32>, dispute_id: &BytesN<32>) -> DataKey {
    DataKey::Dispute(tenant_id.clone(), dispute_id.clone())
}

pub fn remedy_key(tenant_id: &BytesN<32>, dispute_id: &BytesN<32>, nonce: u32) -> DataKey {
    DataKey::Remedy(tenant_id.clone(), dispute_id.clone(), nonce)
}

pub fn role_key(tenant_id: &BytesN<32>, addr: &Address, role: RoleCode) -> DataKey {
    DataKey::Role(tenant_id.clone(), addr.clone(), role as u32)
}

pub fn evidence_key(
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    content_hash: &BytesN<32>,
) -> DataKey {
    DataKey::EvidenceRef(
        tenant_id.clone(),
        dispute_id.clone(),
        content_hash.clone(),
    )
}

pub fn evidence_count_key(tenant_id: &BytesN<32>, dispute_id: &BytesN<32>) -> DataKey {
    DataKey::EvidenceCount(tenant_id.clone(), dispute_id.clone())
}

// ── Init / admin ──────────────────────────────────────────────────────────────

pub fn is_initialized(env: &Env) -> bool {
    env.storage()
        .instance()
        .has(&DataKey::Initialized)
}

pub fn set_admin(env: &Env, admin: &Address) {
    env.storage()
        .instance()
        .set(&DataKey::Initialized, &true);
    // Admin address stored under GlobalAdmin key.
    env.storage()
        .instance()
        .set(&DataKey::GlobalAdmin, admin);
}

pub fn set_global_admin(env: &Env, admin: &Address) {
    env.storage()
        .instance()
        .set(&DataKey::GlobalAdmin, admin);
}

pub fn get_global_admin(env: &Env) -> Option<Address> {
    env.storage()
        .instance()
        .get(&DataKey::GlobalAdmin)
}

pub fn assert_initialized(env: &Env) -> Result<(), ContractError> {
    if !is_initialized(env) {
        return Err(ContractError::NotInitialized);
    }
    Ok(())
}

pub fn bump_instance(env: &Env, min_ttl: u32, max_ttl: u32) {
    env.storage().instance().extend_ttl(min_ttl, max_ttl);
}

// ── Role accessors ────────────────────────────────────────────────────────────

pub fn set_role(env: &Env, tenant_id: &BytesN<32>, addr: &Address, role: RoleCode) {
    let key = role_key(tenant_id, addr, role);
    env.storage().persistent().set(&key, &true);
    env.storage()
        .persistent()
        .extend_ttl(&key, INSTANCE_MIN_TTL, INSTANCE_MAX_TTL);
}

pub fn remove_role(env: &Env, tenant_id: &BytesN<32>, addr: &Address, role: RoleCode) {
    let key = role_key(tenant_id, addr, role);
    env.storage().persistent().remove(&key);
}

pub fn has_role(env: &Env, tenant_id: &BytesN<32>, addr: &Address, role: RoleCode) -> bool {
    let key = role_key(tenant_id, addr, role);
    env.storage().persistent().get::<_, bool>(&key).unwrap_or(false)
}

pub fn get_role(env: &Env, tenant_id: &BytesN<32>, addr: &Address, role: RoleCode) -> bool {
    has_role(env, tenant_id, addr, role)
}

// ── Dispute accessors ─────────────────────────────────────────────────────────

pub fn save_dispute(env: &Env, key: &DataKey, record: &DisputeRecord) {
    env.storage().persistent().set(key, record);
}

pub fn get_dispute(env: &Env, key: &DataKey) -> Result<DisputeRecord, ContractError> {
    env.storage()
        .persistent()
        .get(key)
        .ok_or(ContractError::NotFound)
}

// ── Remedy accessors ──────────────────────────────────────────────────────────

pub fn save_remedy(env: &Env, key: &DataKey, record: &RemedyRecord) {
    env.storage().persistent().set(key, record);
}

pub fn get_remedy(env: &Env, key: &DataKey) -> Result<RemedyRecord, ContractError> {
    env.storage()
        .persistent()
        .get(key)
        .ok_or(ContractError::NotFound)
}
