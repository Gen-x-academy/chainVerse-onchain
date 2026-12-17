#![no_std]
//! Dataset commitments, contributor approvals, embargo release and credential status lists.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_CONTRIBUTORS: u32 = 16;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Dataset(BytesN<32>, u32),
    DatasetLatest(BytesN<32>),
    Statement(BytesN<32>, u32),
    Approval(BytesN<32>, u32, Address),
    Embargo(BytesN<32>),
    Release(BytesN<32>, Address),
    StatusList(BytesN<32>, u32),
    StatusLatest(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dataset {
    pub commitment: BytesN<32>,
    pub license_hash: BytesN<32>,
    pub custodian: Address,
    pub retention_class: u32,
    pub revoked: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Contributor {
    pub account: Address,
    pub role_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Statement {
    pub statement_hash: BytesN<32>,
    pub output_hash: BytesN<32>,
    pub contributors: Vec<Contributor>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Embargo {
    pub terms_hash: BytesN<32>,
    pub release_ledger: u32,
    pub approvers: Vec<Address>,
    pub quorum: u32,
    pub early_approvals: u32,
    pub released: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StatusList {
    pub root: BytesN<32>,
    pub previous_root: BytesN<32>,
    pub published_at: u64,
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
impl CapstoneVerificationProofs {
    // ---- Dataset commitments (#1537) ----

    /// `commitment` must be a salted hash computed off-chain.
    pub fn register_dataset(
        env: Env,
        operator: Address,
        dataset_id: BytesN<32>,
        commitment: BytesN<32>,
        license_hash: BytesN<32>,
        custodian: Address,
        retention_class: u32,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        let latest_key = DataKey::DatasetLatest(dataset_id.clone());
        let version: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0) + 1;
        let dataset = Dataset {
            commitment,
            license_hash,
            custodian,
            retention_class,
            revoked: false,
        };
        save(&env, &DataKey::Dataset(dataset_id, version), &dataset);
        save(&env, &latest_key, &version);
        Ok(version)
    }

    pub fn revoke_dataset(
        env: Env,
        operator: Address,
        dataset_id: BytesN<32>,
        version: u32,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Dataset(dataset_id, version);
        let mut dataset: Dataset = load(&env, &key)?;
        if dataset.revoked {
            return Err(Error::InvalidState);
        }
        dataset.revoked = true;
        save(&env, &key, &dataset);
        Ok(())
    }

    /// True only for the exact commitment of an unrevoked version.
    pub fn check_dataset(
        env: Env,
        dataset_id: BytesN<32>,
        version: u32,
        commitment: BytesN<32>,
    ) -> Result<bool, Error> {
        let dataset: Dataset = load(&env, &DataKey::Dataset(dataset_id, version))?;
        Ok(!dataset.revoked && dataset.commitment == commitment)
    }

    // ---- Contributor approvals (#1538) ----

    pub fn propose_statement(
        env: Env,
        operator: Address,
        output_id: BytesN<32>,
        version: u32,
        statement: Statement,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        if statement.contributors.is_empty() || statement.contributors.len() > MAX_CONTRIBUTORS {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Statement(output_id, version);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        save(&env, &key, &statement);
        Ok(())
    }

    /// The contributor signs over the exact statement and output hashes.
    pub fn approve_statement(
        env: Env,
        contributor: Address,
        output_id: BytesN<32>,
        version: u32,
        statement_hash: BytesN<32>,
        output_hash: BytesN<32>,
    ) -> Result<(), Error> {
        contributor.require_auth();
        let statement: Statement = load(&env, &DataKey::Statement(output_id.clone(), version))?;
        if statement.statement_hash != statement_hash || statement.output_hash != output_hash {
            return Err(Error::VersionConflict);
        }
        if !statement
            .contributors
            .iter()
            .any(|c| c.account == contributor)
        {
            return Err(Error::Unauthorized);
        }
        save(
            &env,
            &DataKey::Approval(output_id, version, contributor),
            &true,
        );
        Ok(())
    }

    pub fn is_fully_approved(
        env: Env,
        output_id: BytesN<32>,
        version: u32,
    ) -> Result<bool, Error> {
        let statement: Statement = load(&env, &DataKey::Statement(output_id.clone(), version))?;
        Ok(statement.contributors.iter().all(|c| {
            env.storage().persistent().has(&DataKey::Approval(
                output_id.clone(),
                version,
                c.account,
            ))
        }))
    }

    // ---- Embargo scheduler (#1539) ----

    pub fn commit_embargo(
        env: Env,
        operator: Address,
        output_id: BytesN<32>,
        terms_hash: BytesN<32>,
        release_ledger: u32,
        approvers: Vec<Address>,
        quorum: u32,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        if release_ledger <= env.ledger().sequence() || quorum == 0 || quorum > approvers.len() {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Embargo(output_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let embargo = Embargo {
            terms_hash,
            release_ledger,
            approvers,
            quorum,
            early_approvals: 0,
            released: false,
        };
        save(&env, &key, &embargo);
        Ok(())
    }

    pub fn approve_early_release(
        env: Env,
        approver: Address,
        output_id: BytesN<32>,
    ) -> Result<(), Error> {
        approver.require_auth();
        let key = DataKey::Embargo(output_id.clone());
        let mut embargo: Embargo = load(&env, &key)?;
        if !embargo.approvers.contains(&approver) {
            return Err(Error::Unauthorized);
        }
        let marker = DataKey::Release(output_id, approver);
        if env.storage().persistent().has(&marker) {
            return Err(Error::AlreadyExists);
        }
        embargo.early_approvals += 1;
        save(&env, &marker, &true);
        save(&env, &key, &embargo);
        Ok(())
    }

    /// Permitted at `release_ledger`, or earlier with quorum. Emits once.
    pub fn release(env: Env, output_id: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Embargo(output_id.clone());
        let mut embargo: Embargo = load(&env, &key)?;
        if embargo.released {
            return Err(Error::InvalidState);
        }
        if env.ledger().sequence() < embargo.release_ledger
            && embargo.early_approvals < embargo.quorum
        {
            return Err(Error::TooEarly);
        }
        embargo.released = true;
        save(&env, &key, &embargo);
        env.events()
            .publish((symbol_short!("released"), output_id), embargo.terms_hash);
        Ok(())
    }

    // ---- Credential status lists (#1540) ----

    /// Appends a list version; `expected_version` blocks equivocating writes.
    pub fn publish_status_list(
        env: Env,
        operator: Address,
        list_id: BytesN<32>,
        expected_version: u32,
        root: BytesN<32>,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        let latest_key = DataKey::StatusLatest(list_id.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let previous_root = if latest == 0 {
            BytesN::from_array(&env, &[0; 32])
        } else {
            load::<StatusList>(&env, &DataKey::StatusList(list_id.clone(), latest))?.root
        };
        let version = latest + 1;
        let list = StatusList {
            root,
            previous_root,
            published_at: env.ledger().timestamp(),
        };
        save(&env, &DataKey::StatusList(list_id.clone(), version), &list);
        save(&env, &latest_key, &version);
        env.events()
            .publish((symbol_short!("statlist"), list_id), version);
        Ok(version)
    }

    pub fn status_list(env: Env, list_id: BytesN<32>, version: u32) -> Result<StatusList, Error> {
        load(&env, &DataKey::StatusList(list_id, version))
    }
}
