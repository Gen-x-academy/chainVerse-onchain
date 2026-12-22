//! On-chain event emission for the career-reference-disputes contract.
//!
//! # Privacy contract
//!
//! Events must never contain private data. Only structural identifiers
//! (tenant_id, dispute_id), status codes, version numbers, and role codes
//! appear here. No claim text, evidence, identity, payment amounts, or
//! referee narratives are emitted.

use soroban_sdk::{symbol_short, Address, BytesN, Env};

use crate::types::{DisputeCategory, RoleCode};

/// Emitted once at initialization.
pub fn emit_initialized(env: &Env, admin: &Address) {
    env.events()
        .publish((symbol_short!("RD_INIT"),), (admin,));
}

/// Emitted when a role is granted.
pub fn emit_role_granted(
    env: &Env,
    tenant_id: &BytesN<32>,
    grantee: &Address,
    role: RoleCode,
) {
    env.events()
        .publish((symbol_short!("RD_RGRT"),), (tenant_id, grantee, role as u32));
}

/// Emitted when a role is revoked.
pub fn emit_role_revoked(
    env: &Env,
    tenant_id: &BytesN<32>,
    grantee: &Address,
    role: RoleCode,
) {
    env.events()
        .publish((symbol_short!("RD_RREV"),), (tenant_id, grantee, role as u32));
}

/// Emitted when a dispute is opened.
/// Only tenant_id, dispute_id, and category (an integer code) are published.
pub fn emit_dispute_opened(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    category: DisputeCategory,
) {
    env.events()
        .publish(
            (symbol_short!("RD_OPEN"),),
            (tenant_id, dispute_id, category as u32),
        );
}

/// Emitted when a respondent submits their response.
pub fn emit_dispute_responded(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    version: u32,
) {
    env.events()
        .publish((symbol_short!("RD_RESP"),), (tenant_id, dispute_id, version));
}

/// Emitted when an arbitrator resolves a dispute.
pub fn emit_dispute_resolved(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    version: u32,
) {
    env.events()
        .publish((symbol_short!("RD_RSLV"),), (tenant_id, dispute_id, version));
}

/// Emitted when a remedy authorization is recorded.
/// No payment amount or recipient details are emitted.
pub fn emit_remedy_authorized(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    nonce: u32,
) {
    env.events()
        .publish((symbol_short!("RD_RMED"),), (tenant_id, dispute_id, nonce));
}

/// Emitted when a claimant submits an appeal.
pub fn emit_appeal_submitted(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    version: u32,
) {
    env.events()
        .publish((symbol_short!("RD_APPL"),), (tenant_id, dispute_id, version));
}

/// Emitted when an arbitrator reviews an appeal.
pub fn emit_appeal_reviewed(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    version: u32,
) {
    env.events()
        .publish((symbol_short!("RD_ARVW"),), (tenant_id, dispute_id, version));
}

/// Emitted when a dispute reaches its final terminal state.
pub fn emit_dispute_finalized(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    version: u32,
) {
    env.events()
        .publish((symbol_short!("RD_FINL"),), (tenant_id, dispute_id, version));
}

/// Emitted when a claimant withdraws a dispute.
pub fn emit_dispute_withdrawn(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    version: u32,
) {
    env.events()
        .publish((symbol_short!("RD_WDRW"),), (tenant_id, dispute_id, version));
}

/// Emitted when the response/appeal deadline is updated by an admin.
pub fn emit_deadline_updated(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    new_deadline: u64,
) {
    env.events()
        .publish(
            (symbol_short!("RD_DLDL"),),
            (tenant_id, dispute_id, new_deadline),
        );
}

/// Emitted when an evidence reference is attached.
/// Only the sequence number is emitted — not the content hash — so
/// evidence cannot be correlated to its hash through event logs.
pub fn emit_evidence_added(
    env: &Env,
    tenant_id: &BytesN<32>,
    dispute_id: &BytesN<32>,
    sequence: u32,
) {
    env.events()
        .publish((symbol_short!("RD_EVID"),), (tenant_id, dispute_id, sequence));
}
