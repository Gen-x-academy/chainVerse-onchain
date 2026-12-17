#![no_std]

//! Privacy-minimized on-chain primitives for career marketplace safety
//! (CAREER-102..105).
//!
//! Reports, case notes, evidence, interview details, identity documents and
//! private financial payloads stay off-chain; the contract stores only bounded
//! commitments, status codes, counters, timestamps and actor references.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env, Symbol,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;
const MAX_DURATION: u32 = 6_220_800;
const MAX_ROLES: u32 = 32;
const MAX_ROLE_CODE: u32 = 64;
const SECONDS_PER_DAY: u32 = 86_400;

const KIND_REPORT: u32 = 1;
const KIND_CASE: u32 = 2;
const KIND_MEASURE: u32 = 3;
const KIND_DISPUTE: u32 = 4;

const ROLE_REPORTER: u32 = 1;
const ROLE_REVIEWER: u32 = 2;
const ROLE_RESPONDER: u32 = 3;
const ROLE_OPERATOR: u32 = 4;
const ROLE_AUDITOR: u32 = 5;

const REPORT_FILED: u32 = 1;
const REPORT_TRIAGED: u32 = 2;
const REPORT_ESCALATED: u32 = 3;
const REPORT_CLOSED: u32 = 4;

const CASE_NEW: u32 = 1;
const CASE_TRIAGED: u32 = 2;
const CASE_ESCALATED: u32 = 3;
const CASE_CLOSED: u32 = 4;

const MEASURE_ACTIVE: u32 = 1;
const MEASURE_LIFTED: u32 = 2;
const MEASURE_EXPIRED: u32 = 3;

const DISPUTE_OPEN: u32 = 1;
const DISPUTE_RESPONDED: u32 = 2;
const DISPUTE_RESOLVED: u32 = 3;
const DISPUTE_APPEALED: u32 = 4;
const DISPUTE_FINAL: u32 = 5;

const REPORT_TOPIC: Symbol = symbol_short!("CARREP");
const CASE_TOPIC: Symbol = symbol_short!("CARCAS");
const MEASURE_TOPIC: Symbol = symbol_short!("CARMEA");
const DISPUTE_TOPIC: Symbol = symbol_short!("CARDSP");

// Report categories (reason_code on report): 1=scam,2=discrimination,3=harassment,
// 4=fees,5=unsafe_interview,6=impersonation,7=privacy,8=misleading_role.
const REPORT_CATEGORY_MIN: u32 = 1;
const REPORT_CATEGORY_MAX: u32 = 8;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidInput = 6,
    Expired = 7,
    InvalidState = 8,
    StaleVersion = 9,
    RequestConflict = 10,
    ArithmeticOverflow = 11,
    InvalidCommitment = 12,
    RoleLimitReached = 13,
    WrongKind = 14,
    NoClearance = 15,
    ReportNotTriaged = 16,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    SchemaVersion,
    Role(BytesN<32>, Address, u32),
    RoleCount(BytesN<32>, u32),
    Record(u32, BytesN<32>, BytesN<32>, BytesN<32>),
    Request(BytesN<32>, BytesN<32>, BytesN<32>),
}

/// Bounded mutation fields bundled to stay within Soroban's 10-parameter ABI.
/// Unused fields must be zero/empty.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CareerInput {
    pub reference: BytesN<32>,
    pub commitment: BytesN<32>,
    pub aux: BytesN<32>,
    pub score_bps: u32,
    pub threshold_bps: u32,
    pub reason_code: u32,
    pub duration_seconds: u32,
    pub request_id: BytesN<32>,
    pub input_hash: BytesN<32>,
    pub expected_version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CareerRecord {
    pub kind: u32,
    pub state: u32,
    pub subject: Address,
    pub reference: BytesN<32>,
    pub commitment: BytesN<32>,
    pub aux: BytesN<32>,
    pub score_bps: u32,
    pub threshold_bps: u32,
    pub reason_code: u32,
    pub created_at: u64,
    pub expires_at: u64,
    pub version: u32,
    pub access_count: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RequestReceipt {
    pub input_hash: BytesN<32>,
    pub record_id: BytesN<32>,
    pub version: u32,
}

#[contract]
pub struct CareerSafetyContract;

#[contractimpl]
impl CareerSafetyContract {
    // Shared administration: deny-by-default, tenant-scoped roles.

    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::SchemaVersion, &1u32);
        Ok(())
    }

    pub fn version(env: Env) -> Result<u32, ContractError> {
        env.storage()
            .instance()
            .get(&DataKey::SchemaVersion)
            .ok_or(ContractError::NotInitialized)
    }

    pub fn grant_role(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        actor: Address,
        role: u32,
    ) -> Result<(), ContractError> {
        require_admin(&env, &admin)?;
        require_nonzero(&env, &tenant_id)?;
        if !(1..=MAX_ROLE_CODE).contains(&role) {
            return Err(ContractError::InvalidInput);
        }
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        if env.storage().persistent().has(&key) {
            return Ok(());
        }
        let count_key = DataKey::RoleCount(tenant_id.clone(), role);
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        if count >= MAX_ROLES {
            return Err(ContractError::RoleLimitReached);
        }
        env.storage().persistent().set(&key, &true);
        env.storage().persistent().set(&count_key, &(count + 1));
        extend(&env, &key);
        extend(&env, &count_key);
        Ok(())
    }

    pub fn revoke_role(
        env: Env,
        admin: Address,
        tenant_id: BytesN<32>,
        actor: Address,
        role: u32,
    ) -> Result<(), ContractError> {
        require_admin(&env, &admin)?;
        require_nonzero(&env, &tenant_id)?;
        let key = DataKey::Role(tenant_id.clone(), actor.clone(), role);
        if !env.storage().persistent().has(&key) {
            return Ok(());
        }
        let count_key = DataKey::RoleCount(tenant_id.clone(), role);
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        env.storage().persistent().remove(&key);
        if count <= 1 {
            env.storage().persistent().remove(&count_key);
        } else {
            env.storage().persistent().set(&count_key, &(count - 1));
            extend(&env, &count_key);
        }
        Ok(())
    }

    pub fn has_role(env: Env, tenant_id: BytesN<32>, actor: Address, role: u32) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::Role(tenant_id, actor, role))
    }

    // CAREER-102 — report employer or recruiter abuse.
    //
    // `reference` commits to the off-chain report payload (category details,
    // narrative, evidence pointers). `commitment` commits to the subject
    // (employer/recruiter/listing) identifier. `aux` may bind a context handle
    // (e.g. job/application). `reason_code` is the abuse category:
    // 1 scam, 2 discrimination, 3 harassment, 4 fees, 5 unsafe_interview,
    // 6 impersonation, 7 privacy, 8 misleading_role.
    // `score_bps` may carry a caller-supplied severity hint (0-10000).
    pub fn file_abuse_report(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        report_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_REPORTER)?;
        require_nonzero(&env, &tenant_id)?;
        require_nonzero(&env, &project_id)?;
        require_nonzero(&env, &report_id)?;
        require_nonzero(&env, &input.commitment)?;
        require_nonzero(&env, &input.reference)?;
        if !(REPORT_CATEGORY_MIN..=REPORT_CATEGORY_MAX).contains(&input.reason_code) {
            return Err(ContractError::InvalidInput);
        }
        if input.score_bps > 10_000 {
            return Err(ContractError::InvalidInput);
        }
        let key = record_key(KIND_REPORT, &tenant_id, &project_id, &report_id);
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &report_id, &input)? {
            if env.storage().persistent().has(&key) {
                return Ok(version);
            }
        }
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        let record = CareerRecord {
            kind: KIND_REPORT,
            state: REPORT_FILED,
            subject: caller.clone(),
            reference: input.reference.clone(),
            commitment: input.commitment.clone(),
            aux: input.aux.clone(),
            score_bps: input.score_bps,
            threshold_bps: 0,
            reason_code: input.reason_code,
            created_at: now,
            expires_at: 0,
            version: 1,
            access_count: 0,
        };
        env.storage().persistent().set(&key, &record);
        extend(&env, &key);
        finish_request(&env, &tenant_id, &project_id, &report_id, &input, 1);
        emit(
            &env,
            REPORT_TOPIC,
            &tenant_id,
            &project_id,
            &report_id,
            REPORT_FILED,
            1,
        );
        Ok(1)
    }

    pub fn get_report(
        env: Env,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        report_id: BytesN<32>,
    ) -> Result<CareerRecord, ContractError> {
        load_record(&env, KIND_REPORT, &tenant_id, &project_id, &report_id)
    }

    // CAREER-103 — triage career safeguarding cases.
    //
    // `reference` commits to the off-chain case package (jurisdiction policy,
    // routing notes). `commitment` commits to the linked report/subject.
    // `aux` may bind responder queue/assignment commitment.
    // `reason_code` = severity (1-5). `score_bps` = routing flags bitmask:
    // bit0 age-policy, bit1 financial impact, bit2 jurisdiction constraint,
    // bit3 conflict-of-interest. `threshold_bps` = responder availability/SLA
    // bucket (0-10000). `duration_seconds` = triage/escalation timer.
    pub fn open_case(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        case_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_RESPONDER)?;
        require_nonzero(&env, &tenant_id)?;
        require_nonzero(&env, &project_id)?;
        require_nonzero(&env, &case_id)?;
        require_nonzero(&env, &input.commitment)?;
        require_nonzero(&env, &input.reference)?;
        if !(1..=5).contains(&input.reason_code) {
            return Err(ContractError::InvalidInput);
        }
        if input.score_bps > 10_000 || input.threshold_bps > 10_000 {
            return Err(ContractError::InvalidInput);
        }
        let key = record_key(KIND_CASE, &tenant_id, &project_id, &case_id);
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &case_id, &input)? {
            if env.storage().persistent().has(&key) {
                return Ok(version);
            }
        }
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        let expires_at = expiry_from(&env, input.duration_seconds)?;
        let priority = compute_priority(input.reason_code, 0, input.score_bps);
        let record = CareerRecord {
            kind: KIND_CASE,
            state: CASE_NEW,
            subject: caller.clone(),
            reference: input.reference.clone(),
            commitment: input.commitment.clone(),
            aux: input.aux.clone(),
            score_bps: priority,
            threshold_bps: input.threshold_bps,
            reason_code: input.reason_code,
            created_at: now,
            expires_at,
            version: 1,
            access_count: 0,
        };
        env.storage().persistent().set(&key, &record);
        extend(&env, &key);
        finish_request(&env, &tenant_id, &project_id, &case_id, &input, 1);
        emit(&env, CASE_TOPIC, &tenant_id, &project_id, &case_id, CASE_NEW, 1);
        Ok(1)
    }

    pub fn triage_case(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        case_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_REVIEWER)?;
        let mut record = load_record(&env, KIND_CASE, &tenant_id, &project_id, &case_id)?;
        if record.state != CASE_NEW {
            return Err(ContractError::InvalidState);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &case_id, &input)? {
            if record.version == version && record.state == CASE_TRIAGED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        let now = env.ledger().timestamp();
        let age_seconds = now.saturating_sub(record.created_at) as u32;
        record.state = CASE_TRIAGED;
        record.score_bps = compute_priority(record.reason_code, age_seconds, input.score_bps);
        record.threshold_bps = input.threshold_bps;
        if input.duration_seconds > 0 {
            record.expires_at = expiry_from(&env, input.duration_seconds)?;
        }
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        if input.aux != BytesN::from_array(&env, &[0u8; 32]) {
            record.aux = input.aux.clone();
        }
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &case_id, &record);
        finish_request(&env, &tenant_id, &project_id, &case_id, &input, version);
        emit(&env, CASE_TOPIC, &tenant_id, &project_id, &case_id, CASE_TRIAGED, version);
        Ok(version)
    }

    pub fn escalate_case(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        case_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_RESPONDER)?;
        let mut record = load_record(&env, KIND_CASE, &tenant_id, &project_id, &case_id)?;
        if record.state != CASE_TRIAGED {
            return Err(ContractError::InvalidState);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &case_id, &input)? {
            if record.version == version && record.state == CASE_ESCALATED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        record.state = CASE_ESCALATED;
        if input.duration_seconds > 0 {
            record.expires_at = expiry_from(&env, input.duration_seconds)?;
        }
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &case_id, &record);
        finish_request(&env, &tenant_id, &project_id, &case_id, &input, version);
        emit(&env, CASE_TOPIC, &tenant_id, &project_id, &case_id, CASE_ESCALATED, version);
        Ok(version)
    }

    pub fn close_case(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        case_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_RESPONDER)?;
        let mut record = load_record(&env, KIND_CASE, &tenant_id, &project_id, &case_id)?;
        if record.state != CASE_TRIAGED && record.state != CASE_ESCALATED {
            return Err(ContractError::InvalidState);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &case_id, &input)? {
            if record.version == version && record.state == CASE_CLOSED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        record.state = CASE_CLOSED;
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &case_id, &record);
        finish_request(&env, &tenant_id, &project_id, &case_id, &input, version);
        emit(&env, CASE_TOPIC, &tenant_id, &project_id, &case_id, CASE_CLOSED, version);
        Ok(version)
    }

    pub fn get_case(
        env: Env,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        case_id: BytesN<32>,
    ) -> Result<CareerRecord, ContractError> {
        load_record(&env, KIND_CASE, &tenant_id, &project_id, &case_id)
    }

    // CAREER-104 — apply protective marketplace measures.
    //
    // `reference` commits to the affected subject (account/employer/listing).
    // `commitment` commits to the off-chain rationale/evidence bundle.
    // `aux` links a case/report commitment.
    // `reason_code` = scope: 1 discovery, 2 outreach, 3 applications,
    // 4 interviews, 5 offers, 6 payouts, 7 account_access.
    // `duration_seconds` is required (expiry / review deadline).
    pub fn apply_measure(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        measure_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_OPERATOR)?;
        require_nonzero(&env, &tenant_id)?;
        require_nonzero(&env, &project_id)?;
        require_nonzero(&env, &measure_id)?;
        require_nonzero(&env, &input.reference)?;
        require_nonzero(&env, &input.commitment)?;
        if !(1..=7).contains(&input.reason_code) {
            return Err(ContractError::InvalidInput);
        }
        if input.duration_seconds == 0 {
            return Err(ContractError::InvalidInput);
        }
        let key = record_key(KIND_MEASURE, &tenant_id, &project_id, &measure_id);
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &measure_id, &input)? {
            if env.storage().persistent().has(&key) {
                return Ok(version);
            }
        }
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        let expires_at = expiry_from(&env, input.duration_seconds)?;
        let record = CareerRecord {
            kind: KIND_MEASURE,
            state: MEASURE_ACTIVE,
            subject: caller.clone(),
            reference: input.reference.clone(),
            commitment: input.commitment.clone(),
            aux: input.aux.clone(),
            score_bps: 0,
            threshold_bps: 0,
            reason_code: input.reason_code,
            created_at: now,
            expires_at,
            version: 1,
            access_count: 0,
        };
        env.storage().persistent().set(&key, &record);
        extend(&env, &key);
        finish_request(&env, &tenant_id, &project_id, &measure_id, &input, 1);
        emit(&env, MEASURE_TOPIC, &tenant_id, &project_id, &measure_id, MEASURE_ACTIVE, 1);
        Ok(1)
    }

    pub fn lift_measure(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        measure_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_OPERATOR)?;
        let mut record = load_record(&env, KIND_MEASURE, &tenant_id, &project_id, &measure_id)?;
        if record.state != MEASURE_ACTIVE {
            return Err(ContractError::InvalidState);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &measure_id, &input)? {
            if record.version == version && record.state == MEASURE_LIFTED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        let now = env.ledger().timestamp();
        record.state = if is_expired(&record, now) { MEASURE_EXPIRED } else { MEASURE_LIFTED };
        record.version = version;
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        store_record(&env, &tenant_id, &project_id, &measure_id, &record);
        finish_request(&env, &tenant_id, &project_id, &measure_id, &input, version);
        emit(&env, MEASURE_TOPIC, &tenant_id, &project_id, &measure_id, record.state, version);
        Ok(version)
    }

    pub fn get_measure(
        env: Env,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        measure_id: BytesN<32>,
    ) -> Result<CareerRecord, ContractError> {
        load_record(&env, KIND_MEASURE, &tenant_id, &project_id, &measure_id)
    }

    // CAREER-105 — resolve career marketplace disputes.
    //
    // `reference` commits to the disputed subject (offer/credential/payment).
    // `commitment` commits to the claim or outcome/remedy bundle.
    // `aux` commits to evidence/response pointers.
    // `reason_code` = domain: 1 offer, 2 credential, 3 payment, 4 conduct.
    // `threshold_bps` = outcome/remedy code on resolution (0 on open).
    // `duration_seconds` = response/appeal deadline.
    pub fn open_dispute(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        dispute_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_REPORTER)?;
        require_nonzero(&env, &tenant_id)?;
        require_nonzero(&env, &project_id)?;
        require_nonzero(&env, &dispute_id)?;
        require_nonzero(&env, &input.reference)?;
        require_nonzero(&env, &input.commitment)?;
        if !(1..=4).contains(&input.reason_code) {
            return Err(ContractError::InvalidInput);
        }
        let key = record_key(KIND_DISPUTE, &tenant_id, &project_id, &dispute_id);
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &dispute_id, &input)? {
            if env.storage().persistent().has(&key) {
                return Ok(version);
            }
        }
        if env.storage().persistent().has(&key) {
            return Err(ContractError::AlreadyExists);
        }
        let now = env.ledger().timestamp();
        let expires_at = expiry_from(&env, input.duration_seconds)?;
        let record = CareerRecord {
            kind: KIND_DISPUTE,
            state: DISPUTE_OPEN,
            subject: caller.clone(),
            reference: input.reference.clone(),
            commitment: input.commitment.clone(),
            aux: input.aux.clone(),
            score_bps: 0,
            threshold_bps: 0,
            reason_code: input.reason_code,
            created_at: now,
            expires_at,
            version: 1,
            access_count: 0,
        };
        env.storage().persistent().set(&key, &record);
        extend(&env, &key);
        finish_request(&env, &tenant_id, &project_id, &dispute_id, &input, 1);
        emit(&env, DISPUTE_TOPIC, &tenant_id, &project_id, &dispute_id, DISPUTE_OPEN, 1);
        Ok(1)
    }

    pub fn respond_dispute(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        dispute_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_RESPONDER)?;
        let mut record = load_record(&env, KIND_DISPUTE, &tenant_id, &project_id, &dispute_id)?;
        if record.state != DISPUTE_OPEN {
            return Err(ContractError::InvalidState);
        }
        let now = env.ledger().timestamp();
        if is_expired(&record, now) {
            return Err(ContractError::Expired);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &dispute_id, &input)? {
            if record.version == version && record.state == DISPUTE_RESPONDED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        record.state = DISPUTE_RESPONDED;
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        if input.aux != BytesN::from_array(&env, &[0u8; 32]) {
            record.aux = input.aux.clone();
        }
        if input.duration_seconds > 0 {
            record.expires_at = expiry_from(&env, input.duration_seconds)?;
        }
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &dispute_id, &record);
        finish_request(&env, &tenant_id, &project_id, &dispute_id, &input, version);
        emit(&env, DISPUTE_TOPIC, &tenant_id, &project_id, &dispute_id, DISPUTE_RESPONDED, version);
        Ok(version)
    }

    pub fn resolve_dispute(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        dispute_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_REVIEWER)?;
        let mut record = load_record(&env, KIND_DISPUTE, &tenant_id, &project_id, &dispute_id)?;
        if record.state == DISPUTE_RESOLVED || record.state == DISPUTE_APPEALED || record.state == DISPUTE_FINAL {
            return Err(ContractError::InvalidState);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &dispute_id, &input)? {
            if record.version == version && record.state == DISPUTE_RESOLVED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        record.state = DISPUTE_RESOLVED;
        record.threshold_bps = input.threshold_bps; // outcome/remedy code
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        if input.duration_seconds > 0 {
            record.expires_at = expiry_from(&env, input.duration_seconds)?;
        } else {
            record.expires_at = 0;
        }
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &dispute_id, &record);
        finish_request(&env, &tenant_id, &project_id, &dispute_id, &input, version);
        emit(&env, DISPUTE_TOPIC, &tenant_id, &project_id, &dispute_id, DISPUTE_RESOLVED, version);
        Ok(version)
    }

    pub fn appeal_dispute(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        dispute_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_REPORTER)?;
        let mut record = load_record(&env, KIND_DISPUTE, &tenant_id, &project_id, &dispute_id)?;
        if record.state != DISPUTE_RESOLVED {
            return Err(ContractError::InvalidState);
        }
        let now = env.ledger().timestamp();
        if is_expired(&record, now) {
            return Err(ContractError::Expired);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &dispute_id, &input)? {
            if record.version == version && record.state == DISPUTE_APPEALED {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        record.state = DISPUTE_APPEALED;
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        if input.aux != BytesN::from_array(&env, &[0u8; 32]) {
            record.aux = input.aux.clone();
        }
        if input.duration_seconds > 0 {
            record.expires_at = expiry_from(&env, input.duration_seconds)?;
        }
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &dispute_id, &record);
        finish_request(&env, &tenant_id, &project_id, &dispute_id, &input, version);
        emit(&env, DISPUTE_TOPIC, &tenant_id, &project_id, &dispute_id, DISPUTE_APPEALED, version);
        Ok(version)
    }

    pub fn finalize_dispute(
        env: Env,
        caller: Address,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        dispute_id: BytesN<32>,
        input: CareerInput,
    ) -> Result<u32, ContractError> {
        require_role(&env, &tenant_id, &caller, ROLE_OPERATOR)?;
        let mut record = load_record(&env, KIND_DISPUTE, &tenant_id, &project_id, &dispute_id)?;
        if record.state != DISPUTE_APPEALED && record.state != DISPUTE_RESOLVED {
            return Err(ContractError::InvalidState);
        }
        if let Some(version) = begin_request(&env, &tenant_id, &project_id, &dispute_id, &input)? {
            if record.version == version && record.state == DISPUTE_FINAL {
                return Ok(version);
            }
        }
        let version = next_version(record.version, input.expected_version)?;
        record.state = DISPUTE_FINAL;
        if input.threshold_bps > 0 {
            record.threshold_bps = input.threshold_bps;
        }
        if input.commitment != BytesN::from_array(&env, &[0u8; 32]) {
            record.commitment = input.commitment.clone();
        }
        record.expires_at = 0;
        record.version = version;
        store_record(&env, &tenant_id, &project_id, &dispute_id, &record);
        finish_request(&env, &tenant_id, &project_id, &dispute_id, &input, version);
        emit(&env, DISPUTE_TOPIC, &tenant_id, &project_id, &dispute_id, DISPUTE_FINAL, version);
        Ok(version)
    }

    pub fn get_dispute(
        env: Env,
        tenant_id: BytesN<32>,
        project_id: BytesN<32>,
        dispute_id: BytesN<32>,
    ) -> Result<CareerRecord, ContractError> {
        load_record(&env, KIND_DISPUTE, &tenant_id, &project_id, &dispute_id)
    }
}

// --- shared helpers ---

fn require_admin(env: &Env, admin: &Address) -> Result<(), ContractError> {
    admin.require_auth();
    let stored: Address = env
        .storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(ContractError::NotInitialized)?;
    if &stored != admin {
        return Err(ContractError::Unauthorized);
    }
    Ok(())
}

fn require_role(
    env: &Env,
    tenant_id: &BytesN<32>,
    actor: &Address,
    role: u32,
) -> Result<(), ContractError> {
    actor.require_auth();
    if !env
        .storage()
        .persistent()
        .has(&DataKey::Role(tenant_id.clone(), actor.clone(), role))
    {
        return Err(ContractError::Unauthorized);
    }
    Ok(())
}

fn require_nonzero(env: &Env, id: &BytesN<32>) -> Result<(), ContractError> {
    if *id == BytesN::from_array(env, &[0u8; 32]) {
        return Err(ContractError::InvalidInput);
    }
    Ok(())
}

fn record_key(
    kind: u32,
    tenant_id: &BytesN<32>,
    project_id: &BytesN<32>,
    record_id: &BytesN<32>,
) -> DataKey {
    DataKey::Record(kind, tenant_id.clone(), project_id.clone(), record_id.clone())
}

fn load_record(
    env: &Env,
    kind: u32,
    tenant_id: &BytesN<32>,
    project_id: &BytesN<32>,
    record_id: &BytesN<32>,
) -> Result<CareerRecord, ContractError> {
    let record: CareerRecord = env
        .storage()
        .persistent()
        .get(&record_key(kind, tenant_id, project_id, record_id))
        .ok_or(ContractError::NotFound)?;
    if record.kind != kind {
        return Err(ContractError::WrongKind);
    }
    Ok(record)
}

fn store_record(
    env: &Env,
    tenant_id: &BytesN<32>,
    project_id: &BytesN<32>,
    record_id: &BytesN<32>,
    record: &CareerRecord,
) {
    let key = record_key(record.kind, tenant_id, project_id, record_id);
    env.storage().persistent().set(&key, record);
    extend(env, &key);
}

fn extend(env: &Env, key: &DataKey) {
    env.storage()
        .persistent()
        .extend_ttl(key, RECORD_MIN_TTL, RECORD_MAX_TTL);
}

fn expiry_from(env: &Env, duration_seconds: u32) -> Result<u64, ContractError> {
    if duration_seconds == 0 {
        return Ok(0);
    }
    if duration_seconds > MAX_DURATION {
        return Err(ContractError::InvalidInput);
    }
    env.ledger()
        .timestamp()
        .checked_add(duration_seconds as u64)
        .ok_or(ContractError::ArithmeticOverflow)
}

fn is_expired(record: &CareerRecord, now: u64) -> bool {
    record.expires_at != 0 && now >= record.expires_at
}

fn next_version(current: u32, expected: u32) -> Result<u32, ContractError> {
    if current != expected {
        return Err(ContractError::StaleVersion);
    }
    current
        .checked_add(1)
        .ok_or(ContractError::ArithmeticOverflow)
}

fn compute_priority(severity: u32, age_seconds: u32, flags: u32) -> u32 {
    let age_days = age_seconds / SECONDS_PER_DAY;
    let age_bonus = if age_days > 30 { 30 } else { age_days };
    let mut priority = severity * 20 + age_bonus;
    if flags & 1 != 0 {
        priority += 20;
    }
    if flags & 2 != 0 {
        priority += 15;
    }
    if priority > 100 {
        100
    } else {
        priority
    }
}

/// `Some(version)` means the request was already applied; `None` means new.
fn begin_request(
    env: &Env,
    tenant_id: &BytesN<32>,
    project_id: &BytesN<32>,
    record_id: &BytesN<32>,
    input: &CareerInput,
) -> Result<Option<u32>, ContractError> {
    require_nonzero(env, &input.request_id)?;
    require_nonzero(env, &input.input_hash)?;
    let key = DataKey::Request(
        tenant_id.clone(),
        project_id.clone(),
        input.request_id.clone(),
    );
    match env.storage().temporary().get::<_, RequestReceipt>(&key) {
        Some(receipt) => {
            if receipt.input_hash != input.input_hash || &receipt.record_id != record_id {
                return Err(ContractError::RequestConflict);
            }
            env.storage()
                .temporary()
                .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
            Ok(Some(receipt.version))
        }
        None => Ok(None),
    }
}

fn finish_request(
    env: &Env,
    tenant_id: &BytesN<32>,
    project_id: &BytesN<32>,
    record_id: &BytesN<32>,
    input: &CareerInput,
    version: u32,
) {
    let key = DataKey::Request(
        tenant_id.clone(),
        project_id.clone(),
        input.request_id.clone(),
    );
    env.storage().temporary().set(
        &key,
        &RequestReceipt {
            input_hash: input.input_hash.clone(),
            record_id: record_id.clone(),
            version,
        },
    );
    env.storage()
        .temporary()
        .extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
}

fn emit(
    env: &Env,
    topic: Symbol,
    tenant_id: &BytesN<32>,
    project_id: &BytesN<32>,
    id: &BytesN<32>,
    state: u32,
    version: u32,
) {
    env.events().publish(
        (topic,),
        (
            tenant_id.clone(),
            project_id.clone(),
            id.clone(),
            state,
            version,
        ),
    );
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{testutils::Address as _, testutils::Ledger as _, Env};

    fn setup() -> (Env, CareerSafetyContractClient<'static>, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(CareerSafetyContract, ());
        let client = CareerSafetyContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        client.initialize(&admin);
        (env, client, admin)
    }

    fn id(env: &Env, n: u8) -> BytesN<32> {
        BytesN::from_array(env, &[n; 32])
    }

    fn zero(env: &Env) -> BytesN<32> {
        BytesN::from_array(env, &[0u8; 32])
    }

    fn input(env: &Env, reason_code: u32, request_n: u8) -> CareerInput {
        CareerInput {
            reference: id(env, 10),
            commitment: id(env, 11),
            aux: id(env, 12),
            score_bps: 5000,
            threshold_bps: 0,
            reason_code,
            duration_seconds: 0,
            request_id: id(env, request_n),
            input_hash: id(env, request_n + 100),
            expected_version: 0,
        }
    }

    #[test]
    fn test_file_abuse_report_happy_path() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let report = id(&env, 3);
        let reporter = Address::generate(&env);
        client.grant_role(&admin, &tenant, &reporter, &ROLE_REPORTER);

        let v = client.file_abuse_report(&reporter, &tenant, &project, &report, &input(&env, 2, 20));
        assert_eq!(v, 1);

        let rec = client.get_report(&tenant, &project, &report);
        assert_eq!(rec.kind, KIND_REPORT);
        assert_eq!(rec.state, REPORT_FILED);
        assert_eq!(rec.reason_code, 2); // discrimination
        assert_eq!(rec.subject, reporter);
        assert_eq!(rec.version, 1);
    }

    #[test]
    fn test_file_abuse_report_rejects_invalid_category() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let report = id(&env, 3);
        let reporter = Address::generate(&env);
        client.grant_role(&admin, &tenant, &reporter, &ROLE_REPORTER);

        let res = client.try_file_abuse_report(&reporter, &tenant, &project, &report, &input(&env, 9, 20));
        assert_eq!(res, Err(Ok(ContractError::InvalidInput)));
    }

    #[test]
    fn test_file_abuse_report_requires_role() {
        let (env, client, _admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let report = id(&env, 3);
        let reporter = Address::generate(&env);
        // no role granted
        let res = client.try_file_abuse_report(&reporter, &tenant, &project, &report, &input(&env, 1, 20));
        assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
    }

    #[test]
    fn test_file_abuse_report_idempotent() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let report = id(&env, 3);
        let reporter = Address::generate(&env);
        client.grant_role(&admin, &tenant, &reporter, &ROLE_REPORTER);
        let inp = input(&env, 6, 20); // impersonation

        let v1 = client.file_abuse_report(&reporter, &tenant, &project, &report, &inp);
        let v2 = client.file_abuse_report(&reporter, &tenant, &project, &report, &inp);
        assert_eq!(v1, 1);
        assert_eq!(v2, 1);
    }

    #[test]
    fn test_file_abuse_report_conflict_on_reused_request_id() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let report = id(&env, 3);
        let reporter = Address::generate(&env);
        client.grant_role(&admin, &tenant, &reporter, &ROLE_REPORTER);

        let inp = input(&env, 1, 20);
        client.file_abuse_report(&reporter, &tenant, &project, &report, &inp);

        let mut inp2 = inp.clone();
        inp2.input_hash = id(&env, 99); // different payload, same request id
        let res = client.try_file_abuse_report(&reporter, &tenant, &project, &report, &inp2);
        assert_eq!(res, Err(Ok(ContractError::RequestConflict)));
    }

    #[test]
    fn test_tenant_isolation_role() {
        let (env, client, admin) = setup();
        let tenant_a = id(&env, 1);
        let tenant_b = id(&env, 9);
        let project = id(&env, 2);
        let report = id(&env, 3);
        let reporter = Address::generate(&env);
        client.grant_role(&admin, &tenant_a, &reporter, &ROLE_REPORTER);

        // reporter has role in tenant A but not tenant B
        let res = client.try_file_abuse_report(&reporter, &tenant_b, &project, &report, &input(&env, 3, 20));
        assert_eq!(res, Err(Ok(ContractError::Unauthorized)));
    }

    #[test]
    fn test_case_triage_lifecycle_and_priority() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let case = id(&env, 30);
        let responder = Address::generate(&env);
        let reviewer = Address::generate(&env);
        client.grant_role(&admin, &tenant, &responder, &ROLE_RESPONDER);
        client.grant_role(&admin, &tenant, &reviewer, &ROLE_REVIEWER);

        let mut open = input(&env, 4, 40); // severity 4
        open.score_bps = 0b0011; // age-policy + financial impact flags
        open.threshold_bps = 100; // sla bucket
        open.duration_seconds = 3600;
        let v1 = client.open_case(&responder, &tenant, &project, &case, &open);
        assert_eq!(v1, 1);
        let rec = client.get_case(&tenant, &project, &case);
        assert_eq!(rec.state, CASE_NEW);
        assert_eq!(rec.reason_code, 4);
        assert!(rec.score_bps > 0); // priority computed
        assert!(rec.expires_at > 0);

        let mut triage = input(&env, 0, 41);
        triage.expected_version = 1;
        triage.score_bps = 0b0101; // age-policy + jurisdiction
        triage.threshold_bps = 200;
        triage.duration_seconds = 7200;
        let v2 = client.triage_case(&reviewer, &tenant, &project, &case, &triage);
        assert_eq!(v2, 2);
        let rec2 = client.get_case(&tenant, &project, &case);
        assert_eq!(rec2.state, CASE_TRIAGED);
        assert_eq!(rec2.threshold_bps, 200);

        let mut esc = input(&env, 0, 42);
        esc.expected_version = 2;
        esc.duration_seconds = 1800;
        let v3 = client.escalate_case(&responder, &tenant, &project, &case, &esc);
        assert_eq!(v3, 3);
        let rec3 = client.get_case(&tenant, &project, &case);
        assert_eq!(rec3.state, CASE_ESCALATED);
    }

    #[test]
    fn test_case_rejects_invalid_severity_and_stale_version() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let case = id(&env, 31);
        let responder = Address::generate(&env);
        let reviewer = Address::generate(&env);
        client.grant_role(&admin, &tenant, &responder, &ROLE_RESPONDER);
        client.grant_role(&admin, &tenant, &reviewer, &ROLE_REVIEWER);

        let mut bad = input(&env, 9, 50); // invalid severity
        bad.duration_seconds = 100;
        let res = client.try_open_case(&responder, &tenant, &project, &case, &bad);
        assert_eq!(res, Err(Ok(ContractError::InvalidInput)));

        let mut ok = input(&env, 2, 51);
        ok.duration_seconds = 100;
        client.open_case(&responder, &tenant, &project, &case, &ok);

        let mut stale = input(&env, 0, 52);
        stale.expected_version = 99;
        let res2 = client.try_triage_case(&reviewer, &tenant, &project, &case, &stale);
        assert_eq!(res2, Err(Ok(ContractError::StaleVersion)));
    }

    #[test]
    fn test_apply_and_lift_measure() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let measure = id(&env, 60);
        let operator = Address::generate(&env);
        client.grant_role(&admin, &tenant, &operator, &ROLE_OPERATOR);

        let mut inp = input(&env, 6, 60); // payouts scope
        inp.duration_seconds = 86_400;
        let v1 = client.apply_measure(&operator, &tenant, &project, &measure, &inp);
        assert_eq!(v1, 1);
        let rec = client.get_measure(&tenant, &project, &measure);
        assert_eq!(rec.state, MEASURE_ACTIVE);
        assert_eq!(rec.reason_code, 6);
        assert!(rec.expires_at > 0);

        let mut lift = input(&env, 0, 61);
        lift.expected_version = 1;
        let v2 = client.lift_measure(&operator, &tenant, &project, &measure, &lift);
        assert_eq!(v2, 2);
        let rec2 = client.get_measure(&tenant, &project, &measure);
        assert_eq!(rec2.state, MEASURE_LIFTED);
    }

    #[test]
    fn test_measure_requires_expiry_and_valid_scope() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let measure = id(&env, 61);
        let operator = Address::generate(&env);
        client.grant_role(&admin, &tenant, &operator, &ROLE_OPERATOR);

        let mut no_expiry = input(&env, 2, 62);
        no_expiry.duration_seconds = 0;
        let res = client.try_apply_measure(&operator, &tenant, &project, &measure, &no_expiry);
        assert_eq!(res, Err(Ok(ContractError::InvalidInput)));

        let mut bad_scope = input(&env, 9, 63);
        bad_scope.duration_seconds = 100;
        let res2 = client.try_apply_measure(&operator, &tenant, &project, &measure, &bad_scope);
        assert_eq!(res2, Err(Ok(ContractError::InvalidInput)));
    }

    #[test]
    fn test_measure_expired_on_lift() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let measure = id(&env, 62);
        let operator = Address::generate(&env);
        client.grant_role(&admin, &tenant, &operator, &ROLE_OPERATOR);

        let mut inp = input(&env, 7, 64); // account_access
        inp.duration_seconds = 10;
        client.apply_measure(&operator, &tenant, &project, &measure, &inp);

        env.ledger().with_mut(|li| {
            li.timestamp += 100;
        });

        let mut lift = input(&env, 0, 65);
        lift.expected_version = 1;
        let v2 = client.lift_measure(&operator, &tenant, &project, &measure, &lift);
        assert_eq!(v2, 2);
        let rec = client.get_measure(&tenant, &project, &measure);
        assert_eq!(rec.state, MEASURE_EXPIRED);
    }

    #[test]
    fn test_dispute_open_respond_and_idempotent() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let dispute = id(&env, 90);
        let reporter = Address::generate(&env);
        let responder = Address::generate(&env);
        client.grant_role(&admin, &tenant, &reporter, &ROLE_REPORTER);
        client.grant_role(&admin, &tenant, &responder, &ROLE_RESPONDER);

        let mut open = input(&env, 3, 90); // payment dispute
        open.duration_seconds = 1000;
        let v1 = client.open_dispute(&reporter, &tenant, &project, &dispute, &open);
        assert_eq!(v1, 1);
        let v1b = client.open_dispute(&reporter, &tenant, &project, &dispute, &open);
        assert_eq!(v1b, 1); // idempotent

        let mut resp = input(&env, 0, 91);
        resp.expected_version = 1;
        resp.commitment = id(&env, 55);
        let v2 = client.respond_dispute(&responder, &tenant, &project, &dispute, &resp);
        assert_eq!(v2, 2);
        let rec2 = client.get_dispute(&tenant, &project, &dispute);
        assert_eq!(rec2.state, DISPUTE_RESPONDED);
        assert_eq!(rec2.commitment, id(&env, 55));
        assert_eq!(rec2.reason_code, 3);
    }

    #[test]
    fn test_dispute_rejects_invalid_domain_and_unauthorized() {
        let (env, client, admin) = setup();
        let tenant = id(&env, 1);
        let project = id(&env, 2);
        let dispute = id(&env, 91);
        let reporter = Address::generate(&env);
        client.grant_role(&admin, &tenant, &reporter, &ROLE_REPORTER);

        let mut bad = input(&env, 9, 100); // invalid domain
        bad.duration_seconds = 100;
        let res = client.try_open_dispute(&reporter, &tenant, &project, &dispute, &bad);
        assert_eq!(res, Err(Ok(ContractError::InvalidInput)));

        let stranger = Address::generate(&env);
        let mut ok = input(&env, 1, 101); // offer dispute
        ok.duration_seconds = 100;
        let res2 = client.try_open_dispute(&stranger, &tenant, &project, &dispute, &ok);
        assert_eq!(res2, Err(Ok(ContractError::Unauthorized)));
    }
}
