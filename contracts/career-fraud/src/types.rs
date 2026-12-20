use soroban_sdk::{contracttype, Address, String};

/// The category of a career fraud signal.
///
/// Categories are intentionally coarse so that no single bit of information
/// about a user is inadvertently exposed through the signal type.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignalCategory {
    /// Coordinated scam activity across multiple actors.
    CoordinatedScam,
    /// Fake or impersonated employer/recruiter.
    FakeEmployer,
    /// Abuse or reuse of credentials/certificates.
    CredentialAbuse,
    /// Manipulation of payments, payouts, or escrow.
    PaymentManipulation,
    /// Account takeover or unauthorized access.
    AccountTakeover,
    /// Mass unsolicited outreach or spam.
    MassOutreach,
    /// Same or very similar application content submitted by multiple actors.
    LikelyDuplicate,
    /// A submitted credential or document appears to have been reused.
    DocumentReuse,
    /// Evidence values are inconsistent with each other or reference data.
    ManipulatedEvidence,
    /// Multiple applications exhibit coordinated patterns.
    CoordinatedSubmission,
    /// Catch-all for signals that do not fit the above categories.
    Other,
}

/// Current lifecycle state of a fraud signal.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignalStatus {
    /// Signal raised but not yet reviewed by a human.
    Flagged,
    /// Reviewer investigated and confirmed the signal is actionable.
    Confirmed,
    /// Reviewer investigated and found the signal to be a false positive.
    Dismissed,
    /// Applicant has filed an appeal; awaiting reviewer response.
    UnderAppeal,
    /// The appeal was upheld — the signal has been cleared.
    AppealUpheld,
    /// The appeal was rejected — the original signal stands.
    AppealRejected,
}

/// A fraud-signal record attached to one career application/entity.
#[contracttype]
#[derive(Clone, Debug)]
pub struct FraudSignal {
    /// Opaque application/entity identifier (max 64 bytes).
    pub app_id: String,
    /// Category of the signal.
    pub category: SignalCategory,
    /// Current lifecycle status.
    pub status: SignalStatus,
    /// Human-readable description of why this signal was raised.
    pub description: String,
    /// Content-addressed reference to supporting off-chain evidence.
    pub evidence_ref: String,
    /// Advisory integer risk score in 0-100.
    pub risk_score: u32,
    /// Address of the service account that raised the signal.
    pub raised_by: Address,
    /// Ledger timestamp when the signal was first recorded.
    pub raised_at: u64,
    /// Address of the reviewer who last acted on this signal.
    pub reviewer: Option<Address>,
    /// Reviewer's notes on the resolution.
    pub reviewer_notes: String,
    /// Ledger timestamp of the last reviewer action.
    pub reviewed_at: u64,
    /// Whether an appeal is currently on record.
    pub has_appeal: bool,
    /// Applicant-supplied appeal statement.
    pub appeal_statement: String,
    /// Ledger timestamp of the appeal filing.
    pub appealed_at: u64,
    /// Monotonic version for state transitions.
    pub version: u32,
}

/// Summary view — excludes raw evidence_ref and internal reviewer notes.
#[contracttype]
#[derive(Clone, Debug)]
pub struct FraudSignalSummary {
    pub app_id: String,
    pub category: SignalCategory,
    pub status: SignalStatus,
    pub description: String,
    pub risk_score: u32,
    pub raised_at: u64,
    pub reviewed_at: u64,
    pub has_appeal: bool,
    pub version: u32,
}
