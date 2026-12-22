//! Stable error codes for the career-reference-disputes contract.
//!
//! Discriminants are fixed and must never be renumbered after deployment.
//! Extend at the end only.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    // ── Access / init ─────────────────────────────────────────────────────
    /// Contract has not been initialized.
    NotInitialized = 1,
    /// Contract was already initialized.
    AlreadyInitialized = 2,
    /// Caller does not hold the required role.
    Unauthorized = 3,

    // ── Lookup ────────────────────────────────────────────────────────────
    /// The requested record does not exist.
    NotFound = 4,

    // ── Idempotency / concurrency ─────────────────────────────────────────
    /// A dispute with the same ID already exists for a different claimant or
    /// category.
    Conflict = 5,
    /// The `expected_version` does not match the stored version.
    VersionConflict = 6,

    // ── State machine ─────────────────────────────────────────────────────
    /// The requested state transition is not permitted from the current state.
    InvalidTransition = 7,
    /// The dispute is in a terminal state and cannot be modified.
    AlreadyTerminal = 8,

    // ── Input validation ──────────────────────────────────────────────────
    /// A parameter value is out of range or structurally invalid.
    InvalidInput = 9,

    // ── Deadlines ─────────────────────────────────────────────────────────
    /// The response or appeal deadline has passed.
    DeadlineExpired = 10,

    // ── Remedy ────────────────────────────────────────────────────────────
    /// A `Payment` dispute resolution requires a `RemedyInput`.
    RemedyRequired = 11,
    /// A remedy with this nonce was already settled; replay rejected.
    RemedyAlreadySettled = 12,

    // ── Capacity ─────────────────────────────────────────────────────────
    /// Storage cap reached (e.g. too many evidence references).
    CapExceeded = 13,

    // ── Arithmetic ───────────────────────────────────────────────────────
    /// An integer overflow was detected.
    ArithmeticOverflow = 14,
}
