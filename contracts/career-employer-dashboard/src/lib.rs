#![no_std]
//! CAREER-117: Employer hiring dashboard (privacy-minimized, tenant-isolated).
//!
//! Dashboard data (pipelines, funnels, candidate lists) stays off-chain. On-chain
//! this contract stores, per employer *tenant*, a commitment to each published
//! dashboard view, a coarse cohort size (small-cell suppression), a fairness
//! review status, and a tamper-evident audit chain of publications, reviews and
//! accesses. Candidate identities, notes and metrics are never stored or emitted.
//!
//! Isolation: every key is namespaced by `tenant_id`; roles are per tenant, so a
//! member of one tenant has no authority in another.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, Bytes, BytesN, Env,
};

#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
const DOMAIN: &[u8] = b"chainverse.career.employer-dashboard.v1";
/// Smallest cohort a view may describe; smaller cells could re-identify candidates.
pub const MIN_COHORT: u32 = 5;
pub const MAX_COHORT: u32 = 1_000_000;
pub const MAX_VIEWS_PER_TENANT: u32 = 5_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    InvalidInput = 5,
    InvalidState = 6,
    VersionConflict = 7,
    CapExceeded = 8,
    FairnessPending = 9,
    SeparationOfDuty = 10,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Recruiter = 1, // publishes views
    Viewer = 2,    // reads cleared views
    Auditor = 3,   // reviews fairness, reads everything
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewKind {
    Pipeline = 1,
    StageConversion = 2,
    OfferActivity = 3,
    TimeToHire = 4,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fairness {
    Pending = 1,
    Cleared = 2,
    Flagged = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewRecord {
    pub tenant_id: BytesN<32>,
    pub view_id: BytesN<32>,
    pub kind: ViewKind,
    pub metrics_hash: BytesN<32>, // commitment to the off-chain view contents
    pub cohort_size: u32,
    pub fairness: Fairness,
    pub review_hash: BytesN<32>, // commitment to the fairness review (zero until reviewed)
    pub publisher: Address,
    pub reviewer: Option<Address>,
    pub version: u32,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    TenantAdmin(BytesN<32>, Address),
    Member(BytesN<32>, Address),
    View(BytesN<32>, BytesN<32>),
    ViewCount(BytesN<32>),
    AuditSeq(BytesN<32>),
    AuditHead(BytesN<32>),
}

#[contract]
pub struct CareerEmployerDashboard;

#[contractimpl]
impl CareerEmployerDashboard {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    /// Platform admin designates who administers a tenant.
    pub fn set_tenant_admin(env: Env, admin: Address, tenant_id: BytesN<32>, account: Address, active: bool) -> Result<(), Error> {
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin {
            return Err(Error::Unauthorized);
        }
        admin.require_auth();
        let key = DataKey::TenantAdmin(tenant_id.clone(), account.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("tadm_set"),), (tenant_id, account, active));
        Ok(())
    }

    /// Tenant admin assigns (or removes with `role = None`) a member role in its own tenant only.
    pub fn set_member(env: Env, tenant_admin: Address, tenant_id: BytesN<32>, member: Address, role: Option<Role>) -> Result<(), Error> {
        if !env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::NotInitialized);
        }
        tenant_admin.require_auth();
        let ok: bool = env.storage().persistent().get(&DataKey::TenantAdmin(tenant_id.clone(), tenant_admin)).unwrap_or(false);
        if !ok {
            return Err(Error::Unauthorized);
        }
        let key = DataKey::Member(tenant_id.clone(), member.clone());
        match role {
            Some(r) => {
                env.storage().persistent().set(&key, &r);
                env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
            }
            None => env.storage().persistent().remove(&key),
        }
        env.events().publish((symbol_short!("mem_set"),), (tenant_id, member, role));
        Ok(())
    }

    /// Recruiter publishes a view commitment. Any content change bumps the version
    /// and resets the fairness status to `Pending`. Identical re-submission is a no-op.
    pub fn publish_view(
        env: Env,
        recruiter: Address,
        tenant_id: BytesN<32>,
        view_id: BytesN<32>,
        kind: ViewKind,
        metrics_hash: BytesN<32>,
        cohort_size: u32,
        expected_version: u32,
    ) -> Result<ViewRecord, Error> {
        recruiter.require_auth();
        require_role(&env, &tenant_id, &recruiter, &[Role::Recruiter])?;
        if cohort_size < MIN_COHORT || cohort_size > MAX_COHORT || metrics_hash == zero(&env) {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::View(tenant_id.clone(), view_id.clone());
        let existing: Option<ViewRecord> = env.storage().persistent().get(&key);
        let current_version = existing.as_ref().map(|v| v.version).unwrap_or(0);
        if let Some(v) = &existing {
            if expected_version.saturating_add(1) == v.version
                && v.metrics_hash == metrics_hash && v.cohort_size == cohort_size && v.kind == kind && v.publisher == recruiter {
                return Ok(v.clone());
            }
        }
        if expected_version != current_version {
            return Err(Error::VersionConflict);
        }
        if existing.is_none() {
            let count_key = DataKey::ViewCount(tenant_id.clone());
            let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
            if count >= MAX_VIEWS_PER_TENANT {
                return Err(Error::CapExceeded);
            }
            env.storage().persistent().set(&count_key, &(count + 1));
            env.storage().persistent().extend_ttl(&count_key, TTL_MIN, TTL_MAX);
        }
        let rec = ViewRecord {
            tenant_id: tenant_id.clone(),
            view_id: view_id.clone(),
            kind,
            metrics_hash: metrics_hash.clone(),
            cohort_size,
            fairness: Fairness::Pending,
            review_hash: zero(&env),
            publisher: recruiter,
            reviewer: None,
            version: current_version.checked_add(1).ok_or(Error::CapExceeded)?,
            updated_at: env.ledger().timestamp(),
        };
        env.storage().persistent().set(&key, &rec);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        let head = audit(&env, &tenant_id, 1, &view_id, &metrics_hash);
        env.events().publish((symbol_short!("view_pub"),), (tenant_id, view_id, rec.version, head));
        Ok(rec)
    }

    /// Fairness/audit hook: an Auditor clears or flags the current version of a view.
    /// The auditor must not be the publisher (separation of duty). Only a `Pending`
    /// view can be reviewed; republishing re-opens the review.
    pub fn review_fairness(
        env: Env,
        auditor: Address,
        tenant_id: BytesN<32>,
        view_id: BytesN<32>,
        outcome: Fairness,
        review_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<ViewRecord, Error> {
        auditor.require_auth();
        require_role(&env, &tenant_id, &auditor, &[Role::Auditor])?;
        if outcome == Fairness::Pending || review_hash == zero(&env) {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::View(tenant_id.clone(), view_id.clone());
        let mut rec: ViewRecord = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if rec.fairness == outcome && rec.review_hash == review_hash && rec.reviewer == Some(auditor.clone()) && rec.version == expected_version {
            return Ok(rec);
        }
        if rec.version != expected_version {
            return Err(Error::VersionConflict);
        }
        if rec.publisher == auditor {
            return Err(Error::SeparationOfDuty);
        }
        if rec.fairness != Fairness::Pending {
            return Err(Error::InvalidState);
        }
        rec.fairness = outcome;
        rec.review_hash = review_hash.clone();
        rec.reviewer = Some(auditor);
        rec.updated_at = env.ledger().timestamp();
        env.storage().persistent().set(&key, &rec);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        let head = audit(&env, &tenant_id, 2, &view_id, &review_hash);
        env.events().publish((symbol_short!("fair_rev"),), (tenant_id, view_id, outcome, head));
        Ok(rec)
    }

    /// Audited read access. Tenant members only; Viewers see only fairness-cleared
    /// views, Recruiters and Auditors see every view in their tenant.
    pub fn open_view(env: Env, viewer: Address, tenant_id: BytesN<32>, view_id: BytesN<32>) -> Result<ViewRecord, Error> {
        viewer.require_auth();
        let role = member_role(&env, &tenant_id, &viewer).ok_or(Error::Unauthorized)?;
        let rec: ViewRecord = env.storage().persistent().get(&DataKey::View(tenant_id.clone(), view_id.clone())).ok_or(Error::NotFound)?;
        if role == Role::Viewer && rec.fairness != Fairness::Cleared {
            return Err(Error::FairnessPending);
        }
        let head = audit(&env, &tenant_id, 3, &view_id, &rec.metrics_hash);
        env.events().publish((symbol_short!("view_opn"),), (tenant_id, view_id, viewer, head));
        Ok(rec)
    }

    /// Public integrity check: does the presented off-chain view match the committed
    /// one, and has it been fairness-cleared?
    pub fn verify_view(env: Env, tenant_id: BytesN<32>, view_id: BytesN<32>, metrics_hash: BytesN<32>) -> bool {
        match env.storage().persistent().get::<_, ViewRecord>(&DataKey::View(tenant_id, view_id)) {
            Some(v) => v.metrics_hash == metrics_hash && v.fairness == Fairness::Cleared,
            None => false,
        }
    }

    pub fn get_role(env: Env, tenant_id: BytesN<32>, account: Address) -> Option<Role> {
        member_role(&env, &tenant_id, &account)
    }

    pub fn audit_count(env: Env, tenant_id: BytesN<32>) -> u32 {
        env.storage().persistent().get(&DataKey::AuditSeq(tenant_id)).unwrap_or(0)
    }

    pub fn audit_head(env: Env, tenant_id: BytesN<32>) -> BytesN<32> {
        env.storage().persistent().get(&DataKey::AuditHead(tenant_id)).unwrap_or(BytesN::from_array(&env, &[0u8; 32]))
    }
}

fn zero(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[0u8; 32])
}

fn member_role(env: &Env, tenant_id: &BytesN<32>, account: &Address) -> Option<Role> {
    env.storage().persistent().get(&DataKey::Member(tenant_id.clone(), account.clone()))
}

fn require_role(env: &Env, tenant_id: &BytesN<32>, account: &Address, allowed: &[Role]) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) {
        return Err(Error::NotInitialized);
    }
    match member_role(env, tenant_id, account) {
        Some(r) if allowed.contains(&r) => Ok(()),
        _ => Err(Error::Unauthorized),
    }
}

/// Append to the tenant audit hash chain; returns the new head.
fn audit(env: &Env, tenant_id: &BytesN<32>, action: u32, view_id: &BytesN<32>, payload: &BytesN<32>) -> BytesN<32> {
    let seq_key = DataKey::AuditSeq(tenant_id.clone());
    let head_key = DataKey::AuditHead(tenant_id.clone());
    let seq: u32 = env.storage().persistent().get(&seq_key).unwrap_or(0);
    let prev: BytesN<32> = env.storage().persistent().get(&head_key).unwrap_or(zero(env));
    let mut p = Bytes::new(env);
    p.append(&Bytes::from_slice(env, DOMAIN));
    p.append(&Bytes::from_array(env, &tenant_id.to_array()));
    p.append(&Bytes::from_array(env, &prev.to_array()));
    p.append(&Bytes::from_array(env, &seq.to_be_bytes()));
    p.append(&Bytes::from_array(env, &action.to_be_bytes()));
    p.append(&Bytes::from_array(env, &view_id.to_array()));
    p.append(&Bytes::from_array(env, &payload.to_array()));
    let head: BytesN<32> = env.crypto().sha256(&p).into();
    env.storage().persistent().set(&seq_key, &seq.saturating_add(1));
    env.storage().persistent().set(&head_key, &head);
    env.storage().persistent().extend_ttl(&seq_key, TTL_MIN, TTL_MAX);
    env.storage().persistent().extend_ttl(&head_key, TTL_MIN, TTL_MAX);
    head
}
