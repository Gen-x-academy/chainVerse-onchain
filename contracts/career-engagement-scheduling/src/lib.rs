#![no_std]
//! Aggregate engagement, content moderation, interview booking and private busy windows.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_WINDOWS: u32 = 32;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Stats(BytesN<32>, u32),
    Moderation(BytesN<32>),
    Booking(BytesN<32>),
    Connection(Address, Address),
    Busy(Address),
}

/// Counters only; no visitor identifier is ever stored.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stats {
    pub views: u64,
    pub interactions: u64,
    pub contacts: u64,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContentState {
    Reported = 1,
    Unpublished = 2,
    Restored = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Moderation {
    pub state: ContentState,
    pub actor: Address,
    pub reason_hash: BytesN<32>,
    pub time: u64,
    pub version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Window {
    pub start: u64,
    pub end: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Booking {
    pub candidate: Address,
    pub interviewer: Address,
    pub window: Window,
    pub confirmed: bool,
    pub cancelled: bool,
}

const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyExists = 5,
    InvalidState = 6,
    InvalidInput = 7,
    Expired = 8,
    TooEarly = 9,
    CapExceeded = 10,
    VersionConflict = 11,
    Overflow = 12,
}

#[contract]
pub struct CareerEngagementScheduling;

#[contractimpl]
impl CareerEngagementScheduling {
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    /// Grants or revokes the operator role. Nobody holds it by default.
    pub fn set_operator(env: Env, account: Address, active: bool) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        save(&env, &DataKey::Operator(account), &active);
        Ok(())
    }
}

fn require_operator(env: &Env, account: &Address) -> Result<(), Error> {
    account.require_auth();
    let active: bool = env
        .storage()
        .persistent()
        .get(&DataKey::Operator(account.clone()))
        .unwrap_or(false);
    if active {
        Ok(())
    } else {
        Err(Error::Unauthorized)
    }
}

fn load<V: TryFromVal<Env, Val>>(env: &Env, key: &DataKey) -> Result<V, Error> {
    env.storage().persistent().get(key).ok_or(Error::NotFound)
}

fn save<V: IntoVal<Env, Val>>(env: &Env, key: &DataKey, value: &V) {
    env.storage().persistent().set(key, value);
    env.storage()
        .persistent()
        .extend_ttl(key, TTL_MIN, TTL_MAX);
}

#[contractimpl]
impl CareerEngagementScheduling {
    // ---- Engagement analytics (#1561) ----

    /// Adds pre-aggregated, consented counts for a portfolio and source id.
    pub fn add_stats(
        env: Env,
        operator: Address,
        portfolio_id: BytesN<32>,
        source: u32,
        delta: Stats,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Stats(portfolio_id, source);
        let mut total = env
            .storage()
            .persistent()
            .get::<_, Stats>(&key)
            .unwrap_or(Stats {
                views: 0,
                interactions: 0,
                contacts: 0,
            });
        total.views = total.views.saturating_add(delta.views);
        total.interactions = total.interactions.saturating_add(delta.interactions);
        total.contacts = total.contacts.saturating_add(delta.contacts);
        save(&env, &key, &total);
        Ok(())
    }

    pub fn stats(env: Env, portfolio_id: BytesN<32>, source: u32) -> Result<Stats, Error> {
        load(&env, &DataKey::Stats(portfolio_id, source))
    }

    // ---- Abuse protection (#1562) ----

    pub fn report_content(
        env: Env,
        reporter: Address,
        content_id: BytesN<32>,
        reason_hash: BytesN<32>,
    ) -> Result<(), Error> {
        reporter.require_auth();
        let key = DataKey::Moderation(content_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let record = Moderation {
            state: ContentState::Reported,
            actor: reporter,
            reason_hash,
            time: env.ledger().timestamp(),
            version: 1,
        };
        save(&env, &key, &record);
        env.events()
            .publish((symbol_short!("moderate"), content_id), record.state);
        Ok(())
    }

    /// Moderators can unpublish (including unreported content) or restore.
    pub fn moderate(
        env: Env,
        moderator: Address,
        content_id: BytesN<32>,
        unpublish: bool,
        reason_hash: BytesN<32>,
        expected_version: u32,
    ) -> Result<(), Error> {
        require_operator(&env, &moderator)?;
        let key = DataKey::Moderation(content_id.clone());
        let version = env
            .storage()
            .persistent()
            .get::<_, Moderation>(&key)
            .map_or(0, |m| m.version);
        if version != expected_version {
            return Err(Error::VersionConflict);
        }
        let record = Moderation {
            state: if unpublish {
                ContentState::Unpublished
            } else {
                ContentState::Restored
            },
            actor: moderator,
            reason_hash,
            time: env.ledger().timestamp(),
            version: version + 1,
        };
        save(&env, &key, &record);
        env.events()
            .publish((symbol_short!("moderate"), content_id), record.state);
        Ok(())
    }

    pub fn is_published(env: Env, content_id: BytesN<32>) -> bool {
        env.storage()
            .persistent()
            .get::<_, Moderation>(&DataKey::Moderation(content_id))
            .is_none_or(|m| m.state != ContentState::Unpublished)
    }

    // ---- Private calendar availability (#1564) ----

    pub fn connect_calendar(
        env: Env,
        owner: Address,
        connector: Address,
        active: bool,
    ) -> Result<(), Error> {
        owner.require_auth();
        save(&env, &DataKey::Connection(owner, connector), &active);
        Ok(())
    }

    /// Replaces the owner's busy windows. Only times are accepted.
    pub fn import_busy(
        env: Env,
        connector: Address,
        owner: Address,
        windows: Vec<Window>,
    ) -> Result<(), Error> {
        connector.require_auth();
        let connected: bool = env
            .storage()
            .persistent()
            .get(&DataKey::Connection(owner.clone(), connector))
            .unwrap_or(false);
        if !connected {
            return Err(Error::Unauthorized);
        }
        if windows.len() > MAX_WINDOWS {
            return Err(Error::CapExceeded);
        }
        if windows.iter().any(|w| w.start >= w.end) {
            return Err(Error::InvalidInput);
        }
        save(&env, &DataKey::Busy(owner), &windows);
        Ok(())
    }

    // ---- Interview scheduling (#1563) ----

    /// Books if neither party is busy. Times are UTC seconds.
    pub fn book(
        env: Env,
        interviewer: Address,
        candidate: Address,
        booking_id: BytesN<32>,
        window: Window,
    ) -> Result<(), Error> {
        require_operator(&env, &interviewer)?;
        if window.start >= window.end || window.start <= env.ledger().timestamp() {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Booking(booking_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        if overlaps(&env, &interviewer, &window) || overlaps(&env, &candidate, &window) {
            return Err(Error::InvalidState);
        }
        let booking = Booking {
            candidate,
            interviewer,
            window,
            confirmed: false,
            cancelled: false,
        };
        save(&env, &key, &booking);
        Ok(())
    }

    /// Candidate confirmation reserves the slot for both parties.
    pub fn confirm_booking(env: Env, booking_id: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Booking(booking_id);
        let mut booking: Booking = load(&env, &key)?;
        booking.candidate.require_auth();
        if booking.confirmed || booking.cancelled {
            return Err(Error::InvalidState);
        }
        for party in [&booking.candidate, &booking.interviewer] {
            if overlaps(&env, party, &booking.window) {
                return Err(Error::InvalidState);
            }
            let busy_key = DataKey::Busy(party.clone());
            let mut busy: Vec<Window> = env
                .storage()
                .persistent()
                .get(&busy_key)
                .unwrap_or(Vec::new(&env));
            if busy.len() >= MAX_WINDOWS {
                return Err(Error::CapExceeded);
            }
            busy.push_back(booking.window.clone());
            save(&env, &busy_key, &busy);
        }
        booking.confirmed = true;
        save(&env, &key, &booking);
        Ok(())
    }
}

fn overlaps(env: &Env, party: &Address, window: &Window) -> bool {
    env.storage()
        .persistent()
        .get::<_, Vec<Window>>(&DataKey::Busy(party.clone()))
        .is_some_and(|busy| {
            busy.iter()
                .any(|b| window.start < b.end && b.start < window.end)
        })
}

// CAREER-128: minimal offer signer policy (stub).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfferSignerPolicy {
    pub offer_id: BytesN<32>,
    pub signer: Address,
    pub required: bool,
}

// CAREER-129: minimal interview panel quorum attestation (stub).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PanelQuorumAttestation {
    pub interview_id: BytesN<32>,
    pub quorum_met: bool,
    pub attested_by: Address,
    pub attested_at: u64,
}

#[contractimpl]
impl CareerEngagementScheduling {
    /// CAREER-128: set an offer signer policy record.
    pub fn set_offer_signer_policy(env: Env, admin: Address, offer_id: BytesN<32>, signer: Address, required: bool) -> Result<(), Error> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin { return Err(Error::Unauthorized); }
        let policy = OfferSignerPolicy { offer_id: offer_id.clone(), signer, required };
        env.storage().persistent().set(&(symbol_short!("signer"), offer_id), &policy);
        Ok(())
    }

    /// CAREER-129: record an interview panel quorum attestation.
    pub fn attest_panel_quorum(env: Env, attester: Address, interview_id: BytesN<32>, quorum_met: bool) -> Result<(), Error> {
        attester.require_auth();
        let rec = PanelQuorumAttestation { interview_id: interview_id.clone(), quorum_met, attested_by: attester, attested_at: env.ledger().timestamp() };
        env.storage().persistent().set(&(symbol_short!("quorum"), interview_id), &rec);
        Ok(())
    }
}
