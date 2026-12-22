//! On-chain types for reference/referral dispute records.
//!
//! # Privacy
//!
//! Every `*_hash` field is a SHA-256 commitment to an off-chain document.
//! The preimage (actual text, evidence, identity) must stay off-chain.
//! No strings, names, descriptions, or free-text appear in this module.

use soroban_sdk::{contracttype, Address, BytesN};

/// Dispute category — maps to the nine dispute types in CAREER-136.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum DisputeCategory {
    /// Factual error in a reference or referral record.
    Correction = 1,
    /// Disputed authorship of a reference.
    Authorship = 2,
    /// Disputed claimed relationship between parties.
    Relationship = 3,
    /// Work or achievement attributed to wrong person.
    Attribution = 4,
    /// Duplicate record or double-submission.
    Duplicate = 5,
    /// Fabricated, forged, or impersonated reference.
    Fraud = 6,
    /// Claimant disputes referral eligibility.
    Eligibility = 7,
    /// Referral payment amount or eligibility disputed.
    Payment = 8,
    /// Reference or referral submitted in retaliation.
    Retaliation = 9,
}

/// Lifecycle state of a dispute.
///
/// Terminal states: `Resolved`, `Final`, `Withdrawn`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum DisputeStatus {
    /// Dispute opened; awaiting respondent response.
    Open = 1,
    /// Respondent has submitted their response.
    Responded = 2,
    /// Arbitrator has issued a resolution.
    Resolved = 3,
    /// Claimant has appealed the resolution.
    Appealed = 4,
    /// Arbitrator has reviewed the appeal.
    AppealReviewed = 5,
    /// Dispute is closed with no further recourse (terminal).
    Final = 6,
    /// Claimant withdrew the dispute (terminal).
    Withdrawn = 7,
}

/// Authorization role within a tenant scope.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum RoleCode {
    /// May open disputes, submit appeals, and withdraw.
    Claimant = 1,
    /// May respond to disputes.
    Respondent = 2,
    /// May resolve disputes, review appeals, and finalize.
    Arbitrator = 3,
    /// May grant/revoke roles and set deadlines.
    Admin = 4,
}

/// The immutable dispute record stored on-chain.
///
/// All `*_hash` fields are SHA-256 commitments to off-chain content.
/// No private document text, names, or identifiers appear here.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeRecord {
    /// Tenant that owns this dispute.
    pub tenant_id: BytesN<32>,
    /// Unique dispute identifier (opaque, assigned by the caller).
    pub dispute_id: BytesN<32>,
    /// SHA-256 hash of the external reference/referral record identifier.
    /// The raw identifier (which may carry private info) stays off-chain.
    pub ref_id_hash: BytesN<32>,
    /// Type of dispute.
    pub category: DisputeCategory,
    /// Address of the party that opened the dispute.
    pub claimant: Address,
    /// Address of the party that must respond.
    pub respondent: Address,
    /// SHA-256 commitment to the claimant's claim document (off-chain).
    /// After resolution this field holds the outcome commitment.
    pub claim_hash: BytesN<32>,
    /// SHA-256 commitment to supporting evidence (off-chain).
    /// After appeal this field holds the appeal commitment.
    pub evidence_hash: BytesN<32>,
    /// SHA-256 commitment to the respondent's response (off-chain).
    /// After appeal review this field holds the review commitment.
    pub response_hash: BytesN<32>,
    /// Monotonic counter for remedy authorizations; 0 means none yet issued.
    pub remedy_nonce: u32,
    /// Current lifecycle state.
    pub status: DisputeStatus,
    /// Unix timestamp after which the current phase expires.
    pub response_deadline: u64,
    /// Optimistic concurrency version; starts at 1.
    pub version: u32,
    /// Unix timestamp when the dispute was opened.
    pub opened_at: u64,
    /// Unix timestamp of the last state change.
    pub updated_at: u64,
}

/// Input payload for opening a dispute.
///
/// Private content (evidence files, identity, payment details) must be
/// reduced to SHA-256 hashes before submission.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeInput {
    /// SHA-256 hash of the external reference/referral record ID.
    pub ref_id_hash: BytesN<32>,
    /// Category of the dispute.
    pub category: DisputeCategory,
    /// Address of the party that must respond.
    pub respondent: Address,
    /// SHA-256 commitment to the claimant's claim document.
    pub claim_hash: BytesN<32>,
    /// SHA-256 commitment to initial supporting evidence.
    pub evidence_hash: BytesN<32>,
    /// How many seconds the respondent has to reply.
    pub response_window_seconds: u32,
}

/// A content-addressed evidence reference.
///
/// Only the hash is stored on-chain. The actual file, text, or exhibit
/// lives exclusively off-chain.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvidenceRef {
    /// SHA-256 content hash of the off-chain evidence file.
    pub content_hash: BytesN<32>,
    /// Who submitted this reference.
    pub submitted_by: Address,
    /// When it was attached.
    pub submitted_at: u64,
    /// 1-based sequence number within the dispute.
    pub sequence: u32,
}

/// Input payload for a remedy authorization (Payment disputes only).
///
/// Actual transfer amounts, account numbers, and payment details must
/// not appear here. `authorization_hash` commits to the full off-chain
/// remedy specification.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemedyInput {
    /// SHA-256 commitment to the off-chain remedy authorization document.
    /// This document specifies amounts, conditions, and routing — all private.
    pub authorization_hash: BytesN<32>,
    /// Address authorized to receive/execute the remedy.
    pub recipient: Address,
}

/// On-chain remedy authorization record.
///
/// Nonce-protected to prevent double-settlement. Actual payment
/// execution happens off-chain or in a separate escrow contract.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemedyRecord {
    /// Tenant that owns this remedy.
    pub tenant_id: BytesN<32>,
    /// Dispute this remedy belongs to.
    pub dispute_id: BytesN<32>,
    /// Monotonic nonce; each settled remedy has a unique nonce.
    pub nonce: u32,
    /// SHA-256 commitment to the remedy specification (off-chain).
    pub authorization_hash: BytesN<32>,
    /// Address authorized to receive/execute the remedy.
    pub recipient: Address,
    /// Arbitrator who authorized this remedy.
    pub authorized_by: Address,
    /// When the authorization was recorded.
    pub authorized_at: u64,
}
