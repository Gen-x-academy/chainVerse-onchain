#![no_std]
//! Privacy-minimized on-chain primitives for Career Launchpad offer lifecycle.
//!
//! CAREER-088: placement record activation from accepted terms.
//! CAREER-089: employer-initiated withdrawal/rescission with immutable history.
//! CAREER-090: e-signature integration attestation (envelope/hash/status/expiry).
//! CAREER-091: authorized export receipt for candidate offer records.
//!
//! Private content (resumes, answers, identity evidence, accommodations,
//! interview notes, financial documents, offer terms text, signatures) stays
//! off-chain. On-chain state stores only IDs, addresses, hashes, timestamps,
//! status codes, and reason codes.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env, Vec,
};

const CONTRACT_VERSION: u32 = 1;
const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;
const MAX_HISTORY: u32 = 32;

const OP_ISSUE: u32 = 1;
const OP_SIGNING: u32 = 2;
const OP_WITHDRAW: u32 = 3;
const OP_RESCIND: u32 = 4;
const OP_PLACEMENT: u32 = 5;
const OP_EXPORT: u32 = 6;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidState = 6,
    StaleVersion = 7,
    RequestConflict = 8,
    TenantMismatch = 9,
    InvalidInput = 10,
    Expired = 11,
    HistoryFull = 12,
    RoleLimitReached = 13,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Issuer = 1,       // employer-side authorized actor
    SignerOps = 2,    // e-signature integration callback actor
    Exporter = 3,     // authorized export generator
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OfferState {
    Issued = 1,
    SigningPending = 2,
    Signed = 3,
    Withdrawn = 4,
    Rescinded = 5,
    Accepted = 6,
    Expired = 7,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlacementState {
    Active = 1,
    Completed = 2,
    Cancelled = 3,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SigningStatus {
    EnvelopeCreated = 1,
    Delivered = 2,
    Signed = 3,
    Declined = 4,
    Expired = 5,
    Voided = 6,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Role(BytesN<32>, Address, Role),
    Offer(BytesN<32>, BytesN<32>),            // (tenant_id, offer_id)
    OfferHistory(BytesN<32>, BytesN<32>),     // (tenant_id, offer_id)
    Signing(BytesN<32>, BytesN<32>),          // (tenant_id, offer_id)
    Placement(BytesN<32>, BytesN<32>),        // (tenant_id, placement_id)
    PlacementByOffer(BytesN<32>, BytesN<32>), // (tenant_id, offer_id) -> placement_id
    ExportReceipt(BytesN<32>, BytesN<32>),    // (tenant_id, export_id)
    Request(BytesN<32>, BytesN<32>, u32),     // (tenant_id, request_id, op)
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestReceipt {
    pub result_id: BytesN<32>,
    pub version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferRecord {
    pub offer_id: BytesN<32>,
    pub tenant_id: BytesN<32>,
    pub candidate: Address,
    pub issuer: Address,
    pub terms_hash: BytesN<32>,
    pub terms_version: u32,
    pub state: OfferState,
    pub expires_at: u64,
    pub created_at: u64,
    pub updated_at: u64,
    pub version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferAction {
    pub actor: Address,
    pub action: u32,
    pub from_state: OfferState,
    pub to_state: OfferState,
    pub reason_code: u32,
    pub reason_hash: Option<BytesN<32>>,
    pub at: u64,
    pub version: u32,
}

/// CAREER-090: on-chain attestation of off-chain e-signature envelope.
/// No document bytes, no signer PII, no signature payloads.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SigningRecord {
    pub offer_id: BytesN<32>,
    pub tenant_id: BytesN<32>,
    pub provider: BytesN<32>,      // opaque provider identifier hash
    pub envelope_hash: BytesN<32>, // hash of provider envelope id/reference
    pub document_hash: BytesN<32>, // hash of document being signed
    pub signer: Address,           // on-chain signer identity
    pub status: SigningStatus,
    pub expires_at: u64,
    pub final_artifact_hash: Option<BytesN<32>>,
    pub updated_at: u64,
    pub version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SigningUpdate {
    pub provider: BytesN<32>,
    pub envelope_hash: BytesN<32>,
    pub document_hash: BytesN<32>,
    pub signer: Address,
    pub status: SigningStatus,
    pub expires_at: u64,
    pub final_artifact_hash: Option<BytesN<32>>,
}

/// CAREER-088: placement activated from accepted terms.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacementRecord {
    pub placement_id: BytesN<32>,
    pub tenant_id: BytesN<32>,
    pub offer_id: BytesN<32>,
    pub candidate: Address,
    pub employer: Address,
    pub role_hash: BytesN<32>,          // hash of role/job reference
    pub terms_hash: BytesN<32>,
    pub start_at: u64,
    pub verification_ref: BytesN<32>,   // hash/ref to off-chain verification bundle
    pub obligations_hash: BytesN<32>,   // hash of obligations summary
    pub state: PlacementState,
    pub created_at: u64,
    pub updated_at: u64,
    pub version: u32,
}

/// CAREER-091: auditable record of an authorized export. The export payload
/// (terms, versions, approvals, actions, signatures, placement summary) is
/// generated off-chain and delivered over a secure channel; this receipt
/// commits to the manifest hash and excludes internal notes by construction.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExportReceipt {
    pub export_id: BytesN<32>,
    pub tenant_id: BytesN<32>,
    pub candidate: Address,
    pub requested_by: Address,
    pub scope_offer_ids: Vec<BytesN<32>>,
    pub manifest_hash: BytesN<32>, // hash of exported package/manifest
    pub include_placement_summary: bool,
    pub created_at: u64,
    pub version: u32,
}
#[contract]
pub struct CareerOffersContract;

#[contractimpl]
impl CareerOffersContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        bump_instance(&env);
        env.events().publish((symbol_short!("careers"), symbol_short!("init")), admin);
        Ok(())
    }

    pub fn grant_role(
        env: Env,
        tenant_id: BytesN<32>,
        actor: Address,
        role: Role,
    ) -> Result<(), ContractError> {
        let admin = require_admin(&env)?;
        admin.require_auth();
        require_tenant(&tenant_id)?;
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        if env.storage().persistent().has(&key) {
            // idempotent grant
            return Ok(());
        }
        env.storage().persistent().set(&key, &true);
        bump_persistent(&env, &key);
        env.events().publish(
            (symbol_short!("careers"), symbol_short!("role_gr")),
            (tenant_id, actor, role as u32),
        );
        Ok(())
    }

    /// CAREER-090 (part A): issue an offer record (privacy-minimized commitment).
    pub fn issue_offer(
        env: Env,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        offer_id: BytesN<32>,
        issuer: Address,
        candidate: Address,
        terms_hash: BytesN<32>,
        terms_version: u32,
        expires_at: u64,
    ) -> Result<OfferRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        require_request(&request_id)?;
        require_role(&env, &tenant_id, &issuer, Role::Issuer)?;
        issuer.require_auth();
        if terms_version == 0 || expires_at <= env.ledger().timestamp() {
            return Err(ContractError::InvalidInput);
        }

        if let Some(existing) = get_request::<OfferRecord>(&env, &tenant_id, &request_id, OP_ISSUE) {
            if existing.offer_id == offer_id {
                return Ok(existing);
            }
            return Err(ContractError::RequestConflict);
        }

        let key = DataKey::Offer(tenant_id.clone(), offer_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }

        let now = env.ledger().timestamp();
        let rec = OfferRecord {
            offer_id: offer_id.clone(),
            tenant_id: tenant_id.clone(),
            candidate: candidate.clone(),
            issuer: issuer.clone(),
            terms_hash,
            terms_version,
            state: OfferState::Issued,
            expires_at,
            created_at: now,
            updated_at: now,
            version: 1,
        };
        env.storage().persistent().set(&key, &rec);
        bump_persistent(&env, &key);

        let mut history: Vec<OfferAction> = Vec::new(&env);
        history.push_back(OfferAction {
            actor: issuer.clone(),
            action: OP_ISSUE,
            from_state: OfferState::Issued,
            to_state: OfferState::Issued,
            reason_code: 0,
            reason_hash: None,
            at: now,
            version: 1,
        });
        let hkey = DataKey::OfferHistory(tenant_id.clone(), offer_id.clone());
        env.storage().persistent().set(&hkey, &history);
        bump_persistent(&env, &hkey);

        set_request(&env, &tenant_id, &request_id, OP_ISSUE, &rec);
        env.events().publish(
            (symbol_short!("careers"), symbol_short!("issued")),
            (tenant_id, offer_id, candidate, issuer, rec.version),
        );
        Ok(rec)
    }

    /// CAREER-090: record e-signature envelope/status callback (idempotent by request).
    /// Stores only hashes/ids/status/expiry; no document content or signature bytes.
    pub fn record_signature_status(
        env: Env,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        offer_id: BytesN<32>,
        actor: Address,
        update: SigningUpdate,
    ) -> Result<SigningRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        require_request(&request_id)?;
        require_role(&env, &tenant_id, &actor, Role::SignerOps)?;
        actor.require_auth();
        if update.expires_at == 0 {
            return Err(ContractError::InvalidInput);
        }

        if let Some(existing) = get_request::<SigningRecord>(&env, &tenant_id, &request_id, OP_SIGNING) {
            if existing.offer_id == offer_id && existing.status as u32 == update.status as u32 {
                return Ok(existing);
            }
            return Err(ContractError::RequestConflict);
        }

        let mut offer = load_offer(&env, &tenant_id, &offer_id)?;
        let now = env.ledger().timestamp();
        if is_terminal_offer(offer.state) {
            return Err(ContractError::InvalidState);
        }
        if now > offer.expires_at && update.status != SigningStatus::Expired {
            // mark offer expired on stale interaction
            offer.state = OfferState::Expired;
            offer.updated_at = now;
            offer.version = offer.version.checked_add(1).ok_or(ContractError::InvalidInput)?;
            store_offer(&env, &offer);
            push_history(&env, &tenant_id, &offer_id, OfferAction {
                actor: actor.clone(), action: OP_SIGNING, from_state: OfferState::Issued,
                to_state: OfferState::Expired, reason_code: 100, reason_hash: None, at: now, version: offer.version,
            })?;
            return Err(ContractError::Expired);
        }

        let skey = DataKey::Signing(tenant_id.clone(), offer_id.clone());
        let (version, prev_status) = if let Some(prev) = env.storage().persistent().get::<_, SigningRecord>(&skey) {
            if prev.tenant_id != tenant_id || prev.offer_id != offer_id {
                return Err(ContractError::TenantMismatch);
            }
            // monotonic-ish: don't allow going back from terminal signing states except same-status replay handled above
            if is_terminal_signing(prev.status) && prev.status != update.status {
                return Err(ContractError::InvalidState);
            }
            (prev.version.checked_add(1).ok_or(ContractError::InvalidInput)?, Some(prev.status))
        } else {
            (1u32, None)
        };

        let rec = SigningRecord {
            offer_id: offer_id.clone(),
            tenant_id: tenant_id.clone(),
            provider: update.provider.clone(),
            envelope_hash: update.envelope_hash.clone(),
            document_hash: update.document_hash.clone(),
            signer: update.signer.clone(),
            status: update.status,
            expires_at: update.expires_at,
            final_artifact_hash: update.final_artifact_hash.clone(),
            updated_at: now,
            version,
        };
        env.storage().persistent().set(&skey, &rec);
        bump_persistent(&env, &skey);

        // reflect into offer state
        let from = offer.state;
        offer.state = match update.status {
            SigningStatus::EnvelopeCreated | SigningStatus::Delivered => OfferState::SigningPending,
            SigningStatus::Signed => OfferState::Signed,
            SigningStatus::Declined | SigningStatus::Voided => OfferState::Withdrawn,
            SigningStatus::Expired => OfferState::Expired,
        };
        offer.updated_at = now;
        offer.version = offer.version.checked_add(1).ok_or(ContractError::InvalidInput)?;
        store_offer(&env, &offer);
        push_history(&env, &tenant_id, &offer_id, OfferAction {
            actor: actor.clone(),
            action: OP_SIGNING,
            from_state: from,
            to_state: offer.state,
            reason_code: update.status as u32,
            reason_hash: None,
            at: now,
            version: offer.version,
        })?;

        set_request(&env, &tenant_id, &request_id, OP_SIGNING, &rec);
        env.events().publish(
            (symbol_short!("careers"), symbol_short!("sign")),
            (tenant_id, offer_id, rec.signer.clone(), update.status as u32, rec.version, prev_status.map(|s| s as u32).unwrap_or(0u32)),
        );
        Ok(rec)
    }
    /// CAREER-089: employer-initiated withdrawal/rescission with immutable history.
    /// `rescinding=true` means rescind (post-acceptance/signed context); otherwise withdraw.
    pub fn withdraw_or_rescind(
        env: Env,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        offer_id: BytesN<32>,
        actor: Address,
        rescinding: bool,
        reason_code: u32,
        reason_hash: BytesN<32>,
        notice_hash: BytesN<32>,
    ) -> Result<OfferRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        require_request(&request_id)?;
        require_role(&env, &tenant_id, &actor, Role::Issuer)?;
        actor.require_auth();
        if reason_code == 0 {
            return Err(ContractError::InvalidInput);
        }

        if let Some(existing) = get_request::<OfferRecord>(&env, &tenant_id, &request_id, if rescinding { OP_RESCIND } else { OP_WITHDRAW }) {
            if existing.offer_id == offer_id {
                return Ok(existing);
            }
            return Err(ContractError::RequestConflict);
        }

        let mut offer = load_offer(&env, &tenant_id, &offer_id)?;
        let now = env.ledger().timestamp();
        let from = offer.state;
        if is_terminal_offer(offer.state) {
            return Err(ContractError::InvalidState);
        }
        // Policy: rescind only allowed from Signed/Accepted; withdraw from Issued/SigningPending/Signed (pre-placement).
        if rescinding {
            match offer.state {
                OfferState::Signed | OfferState::Accepted => {}
                _ => return Err(ContractError::InvalidState),
            }
            offer.state = OfferState::Rescinded;
        } else {
            match offer.state {
                OfferState::Issued | OfferState::SigningPending | OfferState::Signed => {}
                _ => return Err(ContractError::InvalidState),
            }
            offer.state = OfferState::Withdrawn;
        }
        offer.updated_at = now;
        offer.version = offer.version.checked_add(1).ok_or(ContractError::InvalidInput)?;
        store_offer(&env, &offer);

        // notice_hash recorded in event/history anchor; no private notice content on-chain
        let op = if rescinding { OP_RESCIND } else { OP_WITHDRAW };
        push_history(&env, &tenant_id, &offer_id, OfferAction {
            actor: actor.clone(),
            action: op,
            from_state: from,
            to_state: offer.state,
            reason_code,
            reason_hash: Some(reason_hash.clone()),
            at: now,
            version: offer.version,
        })?;
        set_request(&env, &tenant_id, &request_id, op, &offer);
        env.events().publish(
            (symbol_short!("careers"), if rescinding { symbol_short!("rescind") } else { symbol_short!("withdraw") }),
            (tenant_id, offer_id, actor, reason_code, reason_hash, notice_hash, offer.version),
        );
        Ok(offer)
    }

    /// CAREER-088: activate a placement record from an accepted/signed offer.
    pub fn activate_placement(
        env: Env,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        placement_id: BytesN<32>,
        offer_id: BytesN<32>,
        actor: Address,
        role_hash: BytesN<32>,
        start_at: u64,
        verification_ref: BytesN<32>,
        obligations_hash: BytesN<32>,
    ) -> Result<PlacementRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        require_request(&request_id)?;
        require_role(&env, &tenant_id, &actor, Role::Issuer)?;
        actor.require_auth();
        if start_at == 0 {
            return Err(ContractError::InvalidInput);
        }

        if let Some(existing) = get_request::<PlacementRecord>(&env, &tenant_id, &request_id, OP_PLACEMENT) {
            if existing.placement_id == placement_id && existing.offer_id == offer_id {
                return Ok(existing);
            }
            return Err(ContractError::RequestConflict);
        }

        let mut offer = load_offer(&env, &tenant_id, &offer_id)?;
        if offer.state != OfferState::Signed && offer.state != OfferState::Accepted {
            return Err(ContractError::InvalidState);
        }
        if env.ledger().timestamp() > offer.expires_at {
            return Err(ContractError::Expired);
        }
        let by_offer = DataKey::PlacementByOffer(tenant_id.clone(), offer_id.clone());
        if env.storage().persistent().has(&by_offer) {
            return Err(ContractError::AlreadyExists);
        }
        let pkey = DataKey::Placement(tenant_id.clone(), placement_id.clone());
        if env.storage().persistent().has(&pkey) {
            return Err(ContractError::AlreadyExists);
        }

        let now = env.ledger().timestamp();
        let rec = PlacementRecord {
            placement_id: placement_id.clone(),
            tenant_id: tenant_id.clone(),
            offer_id: offer_id.clone(),
            candidate: offer.candidate.clone(),
            employer: offer.issuer.clone(),
            role_hash,
            terms_hash: offer.terms_hash.clone(),
            start_at,
            verification_ref,
            obligations_hash,
            state: PlacementState::Active,
            created_at: now,
            updated_at: now,
            version: 1,
        };
        env.storage().persistent().set(&pkey, &rec);
        bump_persistent(&env, &pkey);
        env.storage().persistent().set(&by_offer, &placement_id);
        bump_persistent(&env, &by_offer);

        // mark offer accepted (lifecycle transition)
        let from = offer.state;
        offer.state = OfferState::Accepted;
        offer.updated_at = now;
        offer.version = offer.version.checked_add(1).ok_or(ContractError::InvalidInput)?;
        store_offer(&env, &offer);
        push_history(&env, &tenant_id, &offer_id, OfferAction {
            actor: actor.clone(),
            action: OP_PLACEMENT,
            from_state: from,
            to_state: OfferState::Accepted,
            reason_code: 0,
            reason_hash: None,
            at: now,
            version: offer.version,
        })?;

        set_request(&env, &tenant_id, &request_id, OP_PLACEMENT, &rec);
        env.events().publish(
            (symbol_short!("careers"), symbol_short!("placed")),
            (tenant_id, placement_id, offer_id, rec.candidate.clone(), rec.version),
        );
        Ok(rec)
    }

    /// CAREER-091: record an authorized export of candidate offer records.
    /// The off-chain export package contains terms/versions/approvals/actions/
    /// signatures/placement summary; internal notes are excluded by policy.
    /// On-chain we store only the manifest hash and scope for auditability.
    pub fn record_export(
        env: Env,
        tenant_id: BytesN<32>,
        request_id: BytesN<32>,
        export_id: BytesN<32>,
        actor: Address,
        candidate: Address,
        scope_offer_ids: Vec<BytesN<32>>,
        manifest_hash: BytesN<32>,
        include_placement_summary: bool,
    ) -> Result<ExportReceipt, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        require_request(&request_id)?;
        // candidate may export own records, or authorized exporter role
        let is_self = actor == candidate;
        if !is_self {
            require_role(&env, &tenant_id, &actor, Role::Exporter)?;
        }
        actor.require_auth();
        if scope_offer_ids.is_empty() {
            return Err(ContractError::InvalidInput);
        }

        if let Some(existing) = get_request::<ExportReceipt>(&env, &tenant_id, &request_id, OP_EXPORT) {
            if existing.export_id == export_id {
                return Ok(existing);
            }
            return Err(ContractError::RequestConflict);
        }

        let ekey = DataKey::ExportReceipt(tenant_id.clone(), export_id.clone());
        if env.storage().persistent().has(&ekey) {
            return Err(ContractError::AlreadyExists);
        }

        // tenant boundary check: every scoped offer must belong to tenant
        let mut i = 0u32;
        while i < scope_offer_ids.len() {
            let oid = scope_offer_ids.get(i).unwrap();
            let _ = load_offer(&env, &tenant_id, &oid)?; // enforces tenant+existence
            i += 1;
        }

        let now = env.ledger().timestamp();
        let rec = ExportReceipt {
            export_id: export_id.clone(),
            tenant_id: tenant_id.clone(),
            candidate: candidate.clone(),
            requested_by: actor.clone(),
            scope_offer_ids,
            manifest_hash,
            include_placement_summary,
            created_at: now,
            version: 1,
        };
        env.storage().persistent().set(&ekey, &rec);
        bump_persistent(&env, &ekey);
        set_request(&env, &tenant_id, &request_id, OP_EXPORT, &rec);
        env.events().publish(
            (symbol_short!("careers"), symbol_short!("export")),
            (tenant_id, export_id, candidate, actor, rec.version),
        );
        Ok(rec)
    }

    // ---- Read helpers (for export assembly / verification) ----

    pub fn get_offer(env: Env, tenant_id: BytesN<32>, offer_id: BytesN<32>) -> Result<OfferRecord, ContractError> {
        require_init(&env)?;
        load_offer(&env, &tenant_id, &offer_id)
    }

    pub fn get_offer_history(
        env: Env,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
    ) -> Result<Vec<OfferAction>, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        let key = DataKey::OfferHistory(tenant_id, offer_id);
        env.storage().persistent().get(&key).ok_or(ContractError::NotFound)
    }

    pub fn get_signing(env: Env, tenant_id: BytesN<32>, offer_id: BytesN<32>) -> Result<SigningRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        let key = DataKey::Signing(tenant_id, offer_id);
        env.storage().persistent().get(&key).ok_or(ContractError::NotFound)
    }

    pub fn get_placement(env: Env, tenant_id: BytesN<32>, placement_id: BytesN<32>) -> Result<PlacementRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        let key = DataKey::Placement(tenant_id, placement_id);
        env.storage().persistent().get(&key).ok_or(ContractError::NotFound)
    }

    pub fn get_placement_for_offer(
        env: Env,
        tenant_id: BytesN<32>,
        offer_id: BytesN<32>,
    ) -> Result<PlacementRecord, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        let by_offer = DataKey::PlacementByOffer(tenant_id.clone(), offer_id);
        let placement_id: BytesN<32> = env.storage().persistent().get(&by_offer).ok_or(ContractError::NotFound)?;
        let key = DataKey::Placement(tenant_id, placement_id);
        env.storage().persistent().get(&key).ok_or(ContractError::NotFound)
    }

    pub fn get_export_receipt(
        env: Env,
        tenant_id: BytesN<32>,
        export_id: BytesN<32>,
    ) -> Result<ExportReceipt, ContractError> {
        require_init(&env)?;
        require_tenant(&tenant_id)?;
        let key = DataKey::ExportReceipt(tenant_id, export_id);
        env.storage().persistent().get(&key).ok_or(ContractError::NotFound)
    }

    pub fn version() -> u32 {
        CONTRACT_VERSION
    }
}

fn bump_instance(env: &Env) {
    env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
}

fn bump_persistent(env: &Env, key: &DataKey) {
    env.storage().persistent().extend_ttl(key, RECORD_MIN_TTL, RECORD_MAX_TTL);
}

fn require_init(env: &Env) -> Result<(), ContractError> {
    if !env.storage().instance().has(&DataKey::Admin) {
        return Err(ContractError::NotInitialized);
    }
    bump_instance(env);
    Ok(())
}

fn require_admin(env: &Env) -> Result<Address, ContractError> {
    let admin: Address = env
        .storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(ContractError::NotInitialized)?;
    bump_instance(env);
    Ok(admin)
}

fn require_tenant(tenant_id: &BytesN<32>) -> Result<(), ContractError> {
    // BytesN<32> is fixed-size; reject all-zero as invalid tenant
    let bytes = tenant_id.to_array();
    let mut all_zero = true;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != 0 {
            all_zero = false;
            break;
        }
        i += 1;
    }
    if all_zero {
        return Err(ContractError::InvalidInput);
    }
    Ok(())
}

fn require_request(request_id: &BytesN<32>) -> Result<(), ContractError> {
    let bytes = request_id.to_array();
    let mut all_zero = true;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != 0 {
            all_zero = false;
            break;
        }
        i += 1;
    }
    if all_zero {
        return Err(ContractError::InvalidInput);
    }
    Ok(())
}

fn require_role(env: &Env, tenant_id: &BytesN<32>, actor: &Address, role: Role) -> Result<(), ContractError> {
    let admin = require_admin(env)?;
    if *actor == admin {
        return Ok(());
    }
    let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
    if env.storage().persistent().has(&key) {
        bump_persistent(env, &key);
        return Ok(());
    }
    Err(ContractError::Unauthorized)
}

fn load_offer(env: &Env, tenant_id: &BytesN<32>, offer_id: &BytesN<32>) -> Result<OfferRecord, ContractError> {
    require_tenant(tenant_id)?;
    let key = DataKey::Offer(tenant_id.clone(), offer_id.clone());
    let rec: OfferRecord = env.storage().persistent().get(&key).ok_or(ContractError::NotFound)?;
    if rec.tenant_id != *tenant_id {
        return Err(ContractError::TenantMismatch);
    }
    bump_persistent(env, &key);
    Ok(rec)
}

fn store_offer(env: &Env, rec: &OfferRecord) {
    let key = DataKey::Offer(rec.tenant_id.clone(), rec.offer_id.clone());
    env.storage().persistent().set(&key, rec);
    bump_persistent(env, &key);
}

fn push_history(
    env: &Env,
    tenant_id: &BytesN<32>,
    offer_id: &BytesN<32>,
    action: OfferAction,
) -> Result<(), ContractError> {
    let key = DataKey::OfferHistory(tenant_id.clone(), offer_id.clone());
    let mut history: Vec<OfferAction> = env.storage().persistent().get(&key).unwrap_or(Vec::new(env));
    if history.len() >= MAX_HISTORY {
        return Err(ContractError::HistoryFull);
    }
    history.push_back(action);
    env.storage().persistent().set(&key, &history);
    bump_persistent(env, &key);
    Ok(())
}

fn is_terminal_offer(state: OfferState) -> bool {
    matches!(state, OfferState::Withdrawn | OfferState::Rescinded | OfferState::Accepted | OfferState::Expired)
}

fn is_terminal_signing(status: SigningStatus) -> bool {
    matches!(status, SigningStatus::Signed | SigningStatus::Declined | SigningStatus::Expired | SigningStatus::Voided)
}

fn get_request<T: soroban_sdk::TryFromVal<Env, soroban_sdk::Val> + Clone>(
    env: &Env,
    tenant_id: &BytesN<32>,
    request_id: &BytesN<32>,
    op: u32,
) -> Option<T> {
    let key = DataKey::Request(tenant_id.clone(), request_id.clone(), op);
    env.storage().persistent().get(&key)
}

fn set_request<T: soroban_sdk::IntoVal<Env, soroban_sdk::Val> + Clone>(
    env: &Env,
    tenant_id: &BytesN<32>,
    request_id: &BytesN<32>,
    op: u32,
    value: &T,
) {
    let key = DataKey::Request(tenant_id.clone(), request_id.clone(), op);
    env.storage().persistent().set(&key, value);
    bump_persistent(env, &key);
}

#[cfg(test)]
mod tests;
