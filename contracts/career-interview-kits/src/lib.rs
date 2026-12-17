#![no_std]
//! Interview access, structured kits, independent feedback and accommodations.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_PARTICIPANTS: u32 = 8;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Interview(BytesN<32>),
    Kit(BytesN<32>, u32),
    KitLatest(BytesN<32>),
    Feedback(BytesN<32>, Address),
    Accommodation(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Interview {
    pub candidate: Address,
    pub interviewers: Vec<Address>,
    pub application_version: u32,
    pub instructions_hash: BytesN<32>,
    pub starts_at: u64,
    pub ends_at: u64,
    pub cancelled: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Feedback {
    pub scores_hash: BytesN<32>,
    pub notes_hash: BytesN<32>,
    pub recommendation: u32,
    pub confidence: u32,
    pub conflict_declared: bool,
    pub application_version: u32,
    pub time: u64,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccommodationState {
    Requested = 1,
    Confirmed = 2,
    Deleted = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Accommodation {
    pub state: AccommodationState,
    pub request_hash: Option<BytesN<32>>,
    pub time: u64,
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
pub struct x;

#[contractimpl]
impl x {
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
impl CareerInterviewKits {
    // ---- Secure interview access (#1565) ----

    pub fn schedule(
        env: Env,
        operator: Address,
        interview_id: BytesN<32>,
        interview: Interview,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        let n = interview.interviewers.len();
        if n == 0
            || n > MAX_PARTICIPANTS
            || interview.starts_at >= interview.ends_at
            || interview.cancelled
        {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Interview(interview_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        save(&env, &key, &interview);
        Ok(())
    }

    pub fn cancel(env: Env, operator: Address, interview_id: BytesN<32>) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Interview(interview_id.clone());
        let mut interview: Interview = load(&env, &key)?;
        if interview.cancelled {
            return Err(Error::InvalidState);
        }
        interview.cancelled = true;
        save(&env, &key, &interview);
        env.events()
            .publish((symbol_short!("cancelled"), interview_id), operator);
        Ok(())
    }

    /// Hash of the encrypted meeting instructions, for current participants only.
    pub fn access(
        env: Env,
        participant: Address,
        interview_id: BytesN<32>,
    ) -> Result<BytesN<32>, Error> {
        participant.require_auth();
        let interview: Interview = load(&env, &DataKey::Interview(interview_id))?;
        if participant != interview.candidate && !interview.interviewers.contains(&participant) {
            return Err(Error::Unauthorized);
        }
        if interview.cancelled {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() > interview.ends_at {
            return Err(Error::Expired);
        }
        Ok(interview.instructions_hash)
    }

    // ---- Structured kits (#1566) ----

    /// Versioned hash of questions, rubric, timing and prohibited topics.
    pub fn publish_kit(
        env: Env,
        operator: Address,
        role_id: BytesN<32>,
        expected_version: u32,
        kit_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        let latest_key = DataKey::KitLatest(role_id.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let version = latest + 1;
        save(&env, &DataKey::Kit(role_id, version), &kit_hash);
        save(&env, &latest_key, &version);
        Ok(version)
    }

    pub fn kit(env: Env, role_id: BytesN<32>, version: u32) -> Result<BytesN<32>, Error> {
        load(&env, &DataKey::Kit(role_id, version))
    }

    // ---- Independent feedback (#1567) ----

    /// Written once by an assigned interviewer, after the start time.
    pub fn submit_feedback(
        env: Env,
        interviewer: Address,
        interview_id: BytesN<32>,
        feedback: Feedback,
    ) -> Result<(), Error> {
        interviewer.require_auth();
        let interview: Interview = load(&env, &DataKey::Interview(interview_id.clone()))?;
        if !interview.interviewers.contains(&interviewer) {
            return Err(Error::Unauthorized);
        }
        if interview.cancelled {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() < interview.starts_at {
            return Err(Error::TooEarly);
        }
        if feedback.application_version != interview.application_version {
            return Err(Error::VersionConflict);
        }
        if feedback.recommendation > 4 || feedback.confidence > 100 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Feedback(interview_id, interviewer);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let mut stored = feedback;
        stored.time = env.ledger().timestamp();
        save(&env, &key, &stored);
        Ok(())
    }

    // ---- Accommodations (#1568) ----

    /// Candidate submits a salted commitment; details stay off-chain.
    pub fn request_accommodation(
        env: Env,
        interview_id: BytesN<32>,
        request_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let interview: Interview = load(&env, &DataKey::Interview(interview_id.clone()))?;
        interview.candidate.require_auth();
        let key = DataKey::Accommodation(interview_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let record = Accommodation {
            state: AccommodationState::Requested,
            request_hash: Some(request_hash),
            time: env.ledger().timestamp(),
        };
        save(&env, &key, &record);
        Ok(())
    }

    pub fn confirm_accommodation(
        env: Env,
        coordinator: Address,
        interview_id: BytesN<32>,
    ) -> Result<(), Error> {
        require_operator(&env, &coordinator)?;
        let key = DataKey::Accommodation(interview_id);
        let mut record: Accommodation = load(&env, &key)?;
        if record.state != AccommodationState::Requested {
            return Err(Error::InvalidState);
        }
        record.state = AccommodationState::Confirmed;
        record.time = env.ledger().timestamp();
        save(&env, &key, &record);
        Ok(())
    }

    /// Candidate erases the commitment from current state.
    pub fn delete_accommodation(env: Env, interview_id: BytesN<32>) -> Result<(), Error> {
        let interview: Interview = load(&env, &DataKey::Interview(interview_id.clone()))?;
        interview.candidate.require_auth();
        let key = DataKey::Accommodation(interview_id);
        let mut record: Accommodation = load(&env, &key)?;
        record.state = AccommodationState::Deleted;
        record.request_hash = None;
        record.time = env.ledger().timestamp();
        save(&env, &key, &record);
        Ok(())
    }
}
