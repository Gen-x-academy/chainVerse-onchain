#![no_std]
//! Internship attestations, revocation and correction, and scoped credential sharing.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_CLAIMS: u32 = 16;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Credential(BytesN<32>),
    History(BytesN<32>, u32),
    Presentation(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Pending = 1,
    Attested = 2,
    Revoked = 3,
    Superseded = 4,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Credential {
    pub employer: Address,
    pub supervisor: Address,
    pub candidate: Address,
    pub claims_hash: BytesN<32>,
    pub state: State,
    pub version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub actor: Address,
    pub reason_hash: BytesN<32>,
    pub time: u64,
    pub state: State,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Presentation {
    pub credential_id: BytesN<32>,
    pub audience: Address,
    pub claim_hashes: Vec<BytesN<32>>,
    pub terms_hash: BytesN<32>,
    pub expires_at: u64,
    pub withdrawn: bool,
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
pub struct CareerCredentialLifecycle;

#[contractimpl]
impl CareerCredentialLifecycle {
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
impl CareerCredentialLifecycle {
    // ---- Completion attestations (#1550) ----

    /// The employer (an operator) proposes; the supervisor confirms.
    pub fn propose_completion(
        env: Env,
        employer: Address,
        credential_id: BytesN<32>,
        supervisor: Address,
        candidate: Address,
        claims_hash: BytesN<32>,
    ) -> Result<(), Error> {
        require_operator(&env, &employer)?;
        if supervisor == employer || supervisor == candidate {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Credential(credential_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let mut credential = Credential {
            employer: employer.clone(),
            supervisor,
            candidate,
            claims_hash,
            state: State::Pending,
            version: 0,
        };
        let reason = BytesN::from_array(&env, &[0; 32]);
        record(
            &env,
            &credential_id,
            &mut credential,
            State::Pending,
            employer,
            reason,
        )
    }

    pub fn confirm_completion(env: Env, credential_id: BytesN<32>) -> Result<(), Error> {
        let mut credential: Credential =
            load(&env, &DataKey::Credential(credential_id.clone()))?;
        let supervisor = credential.supervisor.clone();
        supervisor.require_auth();
        if credential.state != State::Pending {
            return Err(Error::InvalidState);
        }
        let reason = BytesN::from_array(&env, &[0; 32]);
        record(
            &env,
            &credential_id,
            &mut credential,
            State::Attested,
            supervisor,
            reason,
        )
    }

    // ---- Revocation and correction (#1551) ----

    pub fn revoke(
        env: Env,
        credential_id: BytesN<32>,
        expected_version: u32,
        reason_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let mut credential: Credential =
            load(&env, &DataKey::Credential(credential_id.clone()))?;
        let employer = credential.employer.clone();
        employer.require_auth();
        if credential.version != expected_version {
            return Err(Error::VersionConflict);
        }
        if credential.state == State::Revoked {
            return Err(Error::InvalidState);
        }
        record(
            &env,
            &credential_id,
            &mut credential,
            State::Revoked,
            employer,
            reason_hash,
        )
    }

    /// Supersedes the claims; the supervisor must confirm the new version.
    pub fn correct(
        env: Env,
        credential_id: BytesN<32>,
        expected_version: u32,
        claims_hash: BytesN<32>,
        reason_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let mut credential: Credential =
            load(&env, &DataKey::Credential(credential_id.clone()))?;
        let employer = credential.employer.clone();
        employer.require_auth();
        if credential.version != expected_version {
            return Err(Error::VersionConflict);
        }
        if credential.state == State::Revoked {
            return Err(Error::InvalidState);
        }
        credential.claims_hash = claims_hash;
        record(
            &env,
            &credential_id,
            &mut credential,
            State::Pending,
            employer,
            reason_hash,
        )
    }

    pub fn credential(env: Env, credential_id: BytesN<32>) -> Result<Credential, Error> {
        load(&env, &DataKey::Credential(credential_id))
    }

    pub fn change(env: Env, credential_id: BytesN<32>, version: u32) -> Result<Change, Error> {
        load(&env, &DataKey::History(credential_id, version))
    }

    // ---- Sharing (#1552) ----

    pub fn create_presentation(
        env: Env,
        presentation_id: BytesN<32>,
        presentation: Presentation,
    ) -> Result<(), Error> {
        let credential: Credential = load(
            &env,
            &DataKey::Credential(presentation.credential_id.clone()),
        )?;
        credential.candidate.require_auth();
        if credential.state != State::Attested {
            return Err(Error::InvalidState);
        }
        if presentation.claim_hashes.len() > MAX_CLAIMS
            || presentation.expires_at <= env.ledger().timestamp()
            || presentation.withdrawn
        {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Presentation(presentation_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        save(&env, &key, &presentation);
        Ok(())
    }

    pub fn withdraw_presentation(env: Env, presentation_id: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Presentation(presentation_id);
        let mut presentation: Presentation = load(&env, &key)?;
        let credential: Credential = load(
            &env,
            &DataKey::Credential(presentation.credential_id.clone()),
        )?;
        credential.candidate.require_auth();
        presentation.withdrawn = true;
        save(&env, &key, &presentation);
        Ok(())
    }

    /// Returns the selected claims to the named audience while still valid.
    pub fn view_presentation(
        env: Env,
        presentation_id: BytesN<32>,
    ) -> Result<Vec<BytesN<32>>, Error> {
        let presentation: Presentation = load(&env, &DataKey::Presentation(presentation_id))?;
        presentation.audience.require_auth();
        let credential: Credential = load(
            &env,
            &DataKey::Credential(presentation.credential_id.clone()),
        )?;
        if presentation.withdrawn || credential.state != State::Attested {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() >= presentation.expires_at {
            return Err(Error::Expired);
        }
        Ok(presentation.claim_hashes)
    }
}

/// Bumps the version and keeps actor, reason, time and state for it.
fn record(
    env: &Env,
    credential_id: &BytesN<32>,
    credential: &mut Credential,
    state: State,
    actor: Address,
    reason_hash: BytesN<32>,
) -> Result<(), Error> {
    credential.version = credential.version.checked_add(1).ok_or(Error::Overflow)?;
    credential.state = state;
    let change = Change {
        actor,
        reason_hash,
        time: env.ledger().timestamp(),
        state,
    };
    save(
        env,
        &DataKey::History(credential_id.clone(), credential.version),
        &change,
    );
    save(
        env,
        &DataKey::Credential(credential_id.clone()),
        credential,
    );
    env.events().publish(
        (symbol_short!("cred"), credential_id.clone()),
        (state, credential.version),
    );
    Ok(())
}

// CAREER-130: minimal issuer trust registry (stub).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IssuerTrust {
    pub issuer: Address,
    pub trusted: bool,
    pub updated_at: u64,
}

// CAREER-127: privacy-safe application receipt (hash-only, no PII).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationReceipt {
    pub application_id: BytesN<32>,
    pub receipt_hash: BytesN<32>,
    pub issued_at: u64,
}

#[contractimpl]
impl CareerCredentialLifecycle {
    /// CAREER-130: register or update an issuer trust flag.
    pub fn set_issuer_trust(env: Env, admin: Address, issuer: Address, trusted: bool) -> Result<(), Error> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin { return Err(Error::Unauthorized); }
        let record = IssuerTrust { issuer: issuer.clone(), trusted, updated_at: env.ledger().timestamp() };
        env.storage().persistent().set(&issuer, &record);
        Ok(())
    }

    /// CAREER-127: issue a privacy-safe application receipt (hash only).
    pub fn issue_application_receipt(env: Env, admin: Address, application_id: BytesN<32>, receipt_hash: BytesN<32>) -> Result<ApplicationReceipt, Error> {
        admin.require_auth();
        let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
        if stored != admin { return Err(Error::Unauthorized); }
        let receipt = ApplicationReceipt { application_id: application_id.clone(), receipt_hash, issued_at: env.ledger().timestamp() };
        env.storage().persistent().set(&application_id, &receipt);
        Ok(receipt)
    }
}
