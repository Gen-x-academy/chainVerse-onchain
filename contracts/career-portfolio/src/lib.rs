#![no_std]
//! Credential status lists, portable export, portfolio versions and item visibility.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_ITEMS: u32 = 32;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    StatusList(Address, u32),
    StatusLatest(Address),
    Export(BytesN<32>),
    Portfolio(Address, u32),
    PortfolioLatest(Address),
    Visibility(Address, BytesN<32>, Address),
}

/// Bitstring commitment; holders prove their bit off-chain, so nothing on-chain
/// lists recipients.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StatusList {
    pub root: BytesN<32>,
    pub reason_hash: BytesN<32>,
    pub time: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Export {
    pub candidate: Address,
    pub issuer: Address,
    pub package_hash: BytesN<32>,
    pub status_list_version: u32,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Portfolio {
    pub item_ids: Vec<BytesN<32>>,
    pub content_hash: BytesN<32>,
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
impl CareerPortfolio {
    // ---- Status lists (#1553) ----

    /// An issuer (operator) appends a version of its own list.
    pub fn publish_status(
        env: Env,
        issuer: Address,
        expected_version: u32,
        root: BytesN<32>,
        reason_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        require_operator(&env, &issuer)?;
        let latest_key = DataKey::StatusLatest(issuer.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let version = latest + 1;
        let list = StatusList {
            root,
            reason_hash,
            time: env.ledger().timestamp(),
        };
        save(&env, &DataKey::StatusList(issuer.clone(), version), &list);
        save(&env, &latest_key, &version);
        env.events()
            .publish((symbol_short!("statlist"), issuer), version);
        Ok(version)
    }

    pub fn status(env: Env, issuer: Address, version: u32) -> Result<StatusList, Error> {
        load(&env, &DataKey::StatusList(issuer, version))
    }

    // ---- Portable export (#1554) ----

    /// Candidate records the integrity hash of a package built off-chain
    /// against the issuer's current status list.
    pub fn record_export(
        env: Env,
        candidate: Address,
        export_id: BytesN<32>,
        issuer: Address,
        package_hash: BytesN<32>,
    ) -> Result<(), Error> {
        candidate.require_auth();
        let key = DataKey::Export(export_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let status_list_version: u32 = load(&env, &DataKey::StatusLatest(issuer.clone()))?;
        let export = Export {
            candidate,
            issuer,
            package_hash,
            status_list_version,
            created_at: env.ledger().timestamp(),
        };
        save(&env, &key, &export);
        Ok(())
    }

    pub fn export(env: Env, export_id: BytesN<32>) -> Result<Export, Error> {
        load(&env, &DataKey::Export(export_id))
    }

    // ---- Portfolio builder (#1555) ----

    pub fn publish_portfolio(
        env: Env,
        owner: Address,
        expected_version: u32,
        item_ids: Vec<BytesN<32>>,
        content_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        owner.require_auth();
        if item_ids.len() > MAX_ITEMS {
            return Err(Error::CapExceeded);
        }
        let latest_key = DataKey::PortfolioLatest(owner.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let version = latest + 1;
        let portfolio = Portfolio {
            item_ids,
            content_hash,
            time: env.ledger().timestamp(),
        };
        save(&env, &DataKey::Portfolio(owner.clone(), version), &portfolio);
        save(&env, &latest_key, &version);
        env.events()
            .publish((symbol_short!("folio"), owner), version);
        Ok(version)
    }

    pub fn portfolio(env: Env, owner: Address, version: u32) -> Result<Portfolio, Error> {
        load(&env, &DataKey::Portfolio(owner, version))
    }

    // ---- Item visibility (#1556) ----

    /// Time-limited grant of one item to one audience; `until == 0` revokes.
    pub fn set_visibility(
        env: Env,
        owner: Address,
        item_id: BytesN<32>,
        audience: Address,
        until: u64,
    ) -> Result<(), Error> {
        owner.require_auth();
        if until != 0 && until <= env.ledger().timestamp() {
            return Err(Error::InvalidInput);
        }
        save(
            &env,
            &DataKey::Visibility(owner.clone(), item_id.clone(), audience),
            &until,
        );
        env.events()
            .publish((symbol_short!("visible"), owner), (item_id, until));
        Ok(())
    }

    pub fn can_view(env: Env, owner: Address, item_id: BytesN<32>, audience: Address) -> bool {
        let until: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::Visibility(owner, item_id, audience))
            .unwrap_or(0);
        env.ledger().timestamp() < until
    }
}
