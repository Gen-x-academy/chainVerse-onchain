#![no_std]
//! CAREER-116: Candidate career dashboard (privacy-minimized).
//!
//! The dashboard itself (applications, interviews, offers, tasks) lives off-chain.
//! On-chain, a candidate publishes one *commitment* per dashboard section plus a
//! bare item count, can grant time-boxed per-section view rights to named
//! viewers, and anyone can verify that a presented snapshot matches the
//! commitment. No resumes, application answers, interview notes, or PII are stored.

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env};

#[cfg(test)]
mod tests;

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
/// Upper bound for a section item count (sanity bound, prevents unbounded values).
pub const MAX_ITEM_COUNT: u32 = 100_000;
/// Longest view grant: 90 days.
pub const MAX_GRANT_SECONDS: u64 = 90 * 24 * 60 * 60;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidInput = 1,
    VersionConflict = 2,
    NotFound = 3,
    Overflow = 4,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Applications = 1,
    Interviews = 2,
    Offers = 3,
    Credentials = 4,
    Tasks = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectionState {
    pub candidate: Address,
    pub section: Section,
    /// Commitment to the off-chain section snapshot (e.g. salted hash of canonical JSON).
    pub commitment: BytesN<32>,
    pub item_count: u32,
    pub version: u32,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Section(Address, Section),
    Grant(Address, Address, Section), // candidate, viewer, section -> expiry timestamp
}

#[contract]
pub struct CareerCandidateDashboard;

#[contractimpl]
impl CareerCandidateDashboard {
    /// Publish (or refresh) a section commitment. Candidate-only. `expected_version`
    /// must equal the current version (0 for the first publish), so concurrent
    /// writers cannot silently overwrite each other. Re-sending the identical
    /// state at the current version is an idempotent no-op.
    pub fn publish_section(
        env: Env,
        candidate: Address,
        section: Section,
        commitment: BytesN<32>,
        item_count: u32,
        expected_version: u32,
    ) -> Result<SectionState, Error> {
        candidate.require_auth();
        if item_count > MAX_ITEM_COUNT || commitment == BytesN::from_array(&env, &[0u8; 32]) {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Section(candidate.clone(), section);
        let existing: Option<SectionState> = env.storage().persistent().get(&key);
        let current_version = existing.as_ref().map(|s| s.version).unwrap_or(0);

        // Idempotent replay: the same state was already applied as the latest version.
        if let Some(s) = &existing {
            if expected_version.saturating_add(1) == s.version && s.commitment == commitment && s.item_count == item_count {
                env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
                return Ok(s.clone());
            }
        }
        if expected_version != current_version {
            return Err(Error::VersionConflict);
        }
        let state = SectionState {
            candidate: candidate.clone(),
            section,
            commitment,
            item_count,
            version: current_version.checked_add(1).ok_or(Error::Overflow)?,
            updated_at: env.ledger().timestamp(),
        };
        env.storage().persistent().set(&key, &state);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("sec_pub"),), (candidate, section, state.version, state.item_count));
        Ok(state)
    }

    /// Grant a viewer read access to one section until `expires_at` (unix seconds).
    /// The grant authorizes the *off-chain* dashboard service to serve that section
    /// to the viewer; it never exposes content on-chain.
    pub fn grant_view(env: Env, candidate: Address, viewer: Address, section: Section, expires_at: u64) -> Result<(), Error> {
        candidate.require_auth();
        let now = env.ledger().timestamp();
        if viewer == candidate || expires_at <= now || expires_at > now.saturating_add(MAX_GRANT_SECONDS) {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Grant(candidate.clone(), viewer.clone(), section);
        env.storage().persistent().set(&key, &expires_at);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("view_grt"),), (candidate, viewer, section, expires_at));
        Ok(())
    }

    pub fn revoke_view(env: Env, candidate: Address, viewer: Address, section: Section) -> Result<(), Error> {
        candidate.require_auth();
        env.storage().persistent().remove(&DataKey::Grant(candidate.clone(), viewer.clone(), section));
        env.events().publish((symbol_short!("view_rev"),), (candidate, viewer, section));
        Ok(())
    }

    /// Whether `viewer` may currently see `section`. The candidate always may.
    pub fn can_view(env: Env, candidate: Address, viewer: Address, section: Section) -> bool {
        if candidate == viewer {
            return true;
        }
        let exp: Option<u64> = env.storage().persistent().get(&DataKey::Grant(candidate, viewer, section));
        matches!(exp, Some(e) if e > env.ledger().timestamp())
    }

    /// Verify that a snapshot commitment presented off-chain matches the latest
    /// published one. Returns false (never an error) for unknown sections.
    pub fn verify_section(env: Env, candidate: Address, section: Section, commitment: BytesN<32>) -> bool {
        match env.storage().persistent().get::<_, SectionState>(&DataKey::Section(candidate, section)) {
            Some(s) => s.commitment == commitment,
            None => false,
        }
    }

    pub fn get_section(env: Env, candidate: Address, section: Section) -> Option<SectionState> {
        env.storage().persistent().get(&DataKey::Section(candidate, section))
    }
}
