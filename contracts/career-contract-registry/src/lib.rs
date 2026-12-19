#![no_std]
//! CAREER-121: Canonical career contract registry.
//!
//! Tracks, per governance *scope*, which deployed Career contract instance is
//! canonical: its address, ABI version, capability bitmask, network, activation
//! ledger and the instance it supersedes. Only identifiers, enums and numbers
//! are stored; no private career data.
//!
//! Governance is scoped: the registry admin grants governors **per scope**, and a
//! governor can only change entries of the scopes it was granted.
//!
//! Every mutation is a signed *intent* that is domain separated (fixed domain tag,
//! registry address, network id, action, all fields), bound to a per-governor
//! strictly increasing nonce and a bounded expiry ledger, so it can neither be
//! replayed, reordered, nor reused against another registry or network.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short,
    xdr::ToXdr, Address, Bytes, BytesN, Env, Vec,
};

#[cfg(test)]
mod tests;

/// Persistent/instance TTL bounds (ledgers).
const TTL_MIN: u32 = 518_400;
const TTL_MAX: u32 = 1_036_800;
/// Maximum number of ledgers an intent may stay valid.
pub const MAX_INTENT_WINDOW: u32 = 17_280; // ~1 day
/// Maximum number of ledgers an activation may be scheduled ahead.
pub const MAX_ACTIVATION_DELAY: u32 = 518_400; // ~30 days
/// Bounded storage.
pub const MAX_ENTRIES: u32 = 2_000;
pub const MAX_HISTORY_PER_SCOPE: u32 = 32;

/// Capability bits an instance may advertise.
pub const CAP_READ: u32 = 1;
pub const CAP_WRITE: u32 = 2;
pub const CAP_EVENTS: u32 = 4;
pub const CAP_AUDIT: u32 = 8;
pub const CAP_EXPORT: u32 = 16;
pub const CAP_TENANCY: u32 = 32;
pub const ALL_CAPS: u32 = 63;

const DOMAIN: &[u8] = b"chainverse.career.registry.v1";

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    AlreadyRegistered = 5,
    InvalidInput = 6,
    InvalidState = 7,
    WrongNetwork = 8,
    BadNonce = 9,
    IntentExpired = 10,
    ActiveExists = 11,
    CapExceeded = 12,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryStatus {
    /// Registered; canonical once `activation_ledger` is reached.
    Active = 1,
    /// Replaced by a newer instance; never becomes canonical again.
    Superseded = 2,
    /// Withdrawn by governance; terminal.
    Retired = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryEntry {
    pub scope: BytesN<32>,
    pub contract: Address,
    pub network_id: BytesN<32>,
    pub abi_version: u32,
    pub capabilities: u32,
    pub activation_ledger: u32,
    pub status: EntryStatus,
    /// The instance this one replaces, if any.
    pub supersedes: Option<Address>,
    /// The instance that replaced this one, if any.
    pub superseded_by: Option<Address>,
    pub registered_by: Address,
    pub registered_ledger: u32,
    pub intent_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Network,
    Count,
    Governor(BytesN<32>, Address),
    Nonce(Address),
    Entry(Address),
    Active(BytesN<32>),
    History(BytesN<32>),
}

#[contract]
pub struct CareerContractRegistry;

#[contractimpl]
impl CareerContractRegistry {
    /// One-time setup. Pins the registry to the network it was deployed on.
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Network, &env.ledger().network_id());
        env.storage().instance().set(&DataKey::Count, &0u32);
        env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
        Ok(())
    }

    /// Admin grants or revokes governance for exactly one scope.
    pub fn set_governor(env: Env, admin: Address, scope: BytesN<32>, governor: Address, active: bool) -> Result<(), Error> {
        require_admin(&env, &admin)?;
        let key = DataKey::Governor(scope.clone(), governor.clone());
        env.storage().persistent().set(&key, &active);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("gov_set"),), (scope, governor, active));
        Ok(())
    }

    /// Register a new canonical instance for a scope that has no active instance.
    pub fn register(
        env: Env,
        governor: Address,
        scope: BytesN<32>,
        contract: Address,
        network_id: BytesN<32>,
        abi_version: u32,
        capabilities: u32,
        activation_ledger: u32,
        nonce: u64,
        expires_ledger: u32,
    ) -> Result<RegistryEntry, Error> {
        require_governor(&env, &governor, &scope)?;
        validate_instance(&env, &contract, &network_id, abi_version, capabilities, activation_ledger)?;
        let hash = consume_intent(
            &env, &governor, 1, &scope, &contract, &network_id, abi_version, capabilities, activation_ledger, nonce, expires_ledger,
        )?;
        if env.storage().persistent().has(&DataKey::Entry(contract.clone())) {
            return Err(Error::AlreadyRegistered);
        }
        if env.storage().persistent().has(&DataKey::Active(scope.clone())) {
            return Err(Error::ActiveExists);
        }
        let entry = new_entry(&env, &governor, &scope, &contract, &network_id, abi_version, capabilities, activation_ledger, None, hash.clone());
        store_new_entry(&env, &entry)?;
        env.storage().persistent().set(&DataKey::Active(scope.clone()), &contract);
        env.storage().persistent().extend_ttl(&DataKey::Active(scope.clone()), TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("reg_new"),), (scope, contract, abi_version, capabilities, activation_ledger, hash));
        Ok(entry)
    }

    /// Replace the active instance of a scope. The old instance becomes
    /// `Superseded` permanently; the ABI version must strictly increase and
    /// advertised capabilities may not shrink.
    pub fn supersede(
        env: Env,
        governor: Address,
        scope: BytesN<32>,
        new_contract: Address,
        network_id: BytesN<32>,
        abi_version: u32,
        capabilities: u32,
        activation_ledger: u32,
        nonce: u64,
        expires_ledger: u32,
    ) -> Result<RegistryEntry, Error> {
        require_governor(&env, &governor, &scope)?;
        validate_instance(&env, &new_contract, &network_id, abi_version, capabilities, activation_ledger)?;
        let hash = consume_intent(
            &env, &governor, 2, &scope, &new_contract, &network_id, abi_version, capabilities, activation_ledger, nonce, expires_ledger,
        )?;
        if env.storage().persistent().has(&DataKey::Entry(new_contract.clone())) {
            return Err(Error::AlreadyRegistered);
        }
        let old_addr: Address = env.storage().persistent().get(&DataKey::Active(scope.clone())).ok_or(Error::NotFound)?;
        let mut old: RegistryEntry = env.storage().persistent().get(&DataKey::Entry(old_addr.clone())).ok_or(Error::NotFound)?;
        if old.status != EntryStatus::Active {
            return Err(Error::InvalidState);
        }
        if abi_version <= old.abi_version || (capabilities & old.capabilities) != old.capabilities {
            return Err(Error::InvalidInput);
        }
        // The replacement may not activate before the instance it replaces.
        if activation_ledger < old.activation_ledger {
            return Err(Error::InvalidInput);
        }
        let entry = new_entry(&env, &governor, &scope, &new_contract, &network_id, abi_version, capabilities, activation_ledger, Some(old_addr.clone()), hash.clone());
        store_new_entry(&env, &entry)?;
        old.status = EntryStatus::Superseded;
        old.superseded_by = Some(new_contract.clone());
        let old_key = DataKey::Entry(old_addr.clone());
        env.storage().persistent().set(&old_key, &old);
        env.storage().persistent().extend_ttl(&old_key, TTL_MIN, TTL_MAX);
        env.storage().persistent().set(&DataKey::Active(scope.clone()), &new_contract);
        env.storage().persistent().extend_ttl(&DataKey::Active(scope.clone()), TTL_MIN, TTL_MAX);
        env.events().publish((symbol_short!("reg_sup"),), (scope, old_addr, new_contract, abi_version, activation_ledger, hash));
        Ok(entry)
    }

    /// Withdraw an instance. Terminal. If it was the active instance, the scope
    /// is left with no canonical instance until a new one is registered.
    pub fn retire(
        env: Env,
        governor: Address,
        scope: BytesN<32>,
        contract: Address,
        nonce: u64,
        expires_ledger: u32,
    ) -> Result<RegistryEntry, Error> {
        require_governor(&env, &governor, &scope)?;
        let network_id: BytesN<32> = env.storage().instance().get(&DataKey::Network).ok_or(Error::NotInitialized)?;
        let hash = consume_intent(&env, &governor, 3, &scope, &contract, &network_id, 0, 0, 0, nonce, expires_ledger)?;
        let key = DataKey::Entry(contract.clone());
        let mut entry: RegistryEntry = env.storage().persistent().get(&key).ok_or(Error::NotFound)?;
        if entry.scope != scope {
            return Err(Error::Unauthorized);
        }
        if entry.status == EntryStatus::Retired {
            return Err(Error::InvalidState);
        }
        entry.status = EntryStatus::Retired;
        env.storage().persistent().set(&key, &entry);
        env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
        let active_key = DataKey::Active(scope.clone());
        if env.storage().persistent().get::<_, Address>(&active_key) == Some(contract.clone()) {
            env.storage().persistent().remove(&active_key);
        }
        env.events().publish((symbol_short!("reg_ret"),), (scope, contract, hash));
        Ok(entry)
    }

    pub fn get_entry(env: Env, contract: Address) -> Option<RegistryEntry> {
        env.storage().persistent().get(&DataKey::Entry(contract))
    }

    /// The most recently registered instance for a scope (may not be live yet).
    pub fn get_active(env: Env, scope: BytesN<32>) -> Option<Address> {
        env.storage().persistent().get(&DataKey::Active(scope))
    }

    /// The instance clients must use *now*: the active instance once its
    /// activation ledger is reached, otherwise the instance it supersedes.
    pub fn resolve(env: Env, scope: BytesN<32>) -> Option<Address> {
        let active: Address = env.storage().persistent().get(&DataKey::Active(scope))?;
        let entry: RegistryEntry = env.storage().persistent().get(&DataKey::Entry(active.clone()))?;
        if env.ledger().sequence() >= entry.activation_ledger {
            return Some(active);
        }
        entry.supersedes
    }

    pub fn history(env: Env, scope: BytesN<32>) -> Vec<Address> {
        env.storage().persistent().get(&DataKey::History(scope)).unwrap_or(Vec::new(&env))
    }

    pub fn next_nonce(env: Env, governor: Address) -> u64 {
        env.storage().persistent().get(&DataKey::Nonce(governor)).unwrap_or(0)
    }

    pub fn is_governor(env: Env, scope: BytesN<32>, account: Address) -> bool {
        env.storage().persistent().get(&DataKey::Governor(scope, account)).unwrap_or(false)
    }

    pub fn entry_count(env: Env) -> u32 {
        env.storage().instance().get(&DataKey::Count).unwrap_or(0)
    }
}

fn require_admin(env: &Env, admin: &Address) -> Result<(), Error> {
    let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
    if &stored != admin {
        return Err(Error::Unauthorized);
    }
    admin.require_auth();
    Ok(())
}

fn require_governor(env: &Env, governor: &Address, scope: &BytesN<32>) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Admin) {
        return Err(Error::NotInitialized);
    }
    governor.require_auth();
    let ok: bool = env.storage().persistent().get(&DataKey::Governor(scope.clone(), governor.clone())).unwrap_or(false);
    if !ok {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn validate_instance(
    env: &Env,
    contract: &Address,
    network_id: &BytesN<32>,
    abi_version: u32,
    capabilities: u32,
    activation_ledger: u32,
) -> Result<(), Error> {
    let pinned: BytesN<32> = env.storage().instance().get(&DataKey::Network).ok_or(Error::NotInitialized)?;
    if &pinned != network_id {
        return Err(Error::WrongNetwork);
    }
    if abi_version == 0 || capabilities == 0 || (capabilities & !ALL_CAPS) != 0 {
        return Err(Error::InvalidInput);
    }
    if contract == &env.current_contract_address() {
        return Err(Error::InvalidInput);
    }
    let now = env.ledger().sequence();
    if activation_ledger < now || activation_ledger > now.saturating_add(MAX_ACTIVATION_DELAY) {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

/// Validates expiry and nonce, then returns the domain-separated intent hash and
/// advances the governor's nonce. Fails closed on any mismatch, so a replayed,
/// reordered, expired or cross-registry intent cannot take effect.
fn consume_intent(
    env: &Env,
    governor: &Address,
    action: u32,
    scope: &BytesN<32>,
    contract: &Address,
    network_id: &BytesN<32>,
    abi_version: u32,
    capabilities: u32,
    activation_ledger: u32,
    nonce: u64,
    expires_ledger: u32,
) -> Result<BytesN<32>, Error> {
    let now = env.ledger().sequence();
    if expires_ledger < now {
        return Err(Error::IntentExpired);
    }
    if expires_ledger > now.saturating_add(MAX_INTENT_WINDOW) {
        return Err(Error::InvalidInput);
    }
    let nonce_key = DataKey::Nonce(governor.clone());
    let expected: u64 = env.storage().persistent().get(&nonce_key).unwrap_or(0);
    if nonce != expected {
        return Err(Error::BadNonce);
    }

    let mut p = Bytes::new(env);
    p.append(&Bytes::from_slice(env, DOMAIN));
    p.append(&env.current_contract_address().to_xdr(env));
    p.append(&Bytes::from_array(env, &network_id.to_array()));
    p.append(&Bytes::from_array(env, &action.to_be_bytes()));
    p.append(&Bytes::from_array(env, &scope.to_array()));
    p.append(&governor.clone().to_xdr(env));
    p.append(&contract.clone().to_xdr(env));
    p.append(&Bytes::from_array(env, &abi_version.to_be_bytes()));
    p.append(&Bytes::from_array(env, &capabilities.to_be_bytes()));
    p.append(&Bytes::from_array(env, &activation_ledger.to_be_bytes()));
    p.append(&Bytes::from_array(env, &nonce.to_be_bytes()));
    p.append(&Bytes::from_array(env, &expires_ledger.to_be_bytes()));
    let hash: BytesN<32> = env.crypto().sha256(&p).into();

    let next = nonce.checked_add(1).ok_or(Error::CapExceeded)?;
    env.storage().persistent().set(&nonce_key, &next);
    env.storage().persistent().extend_ttl(&nonce_key, TTL_MIN, TTL_MAX);
    Ok(hash)
}

#[allow(clippy::too_many_arguments)]
fn new_entry(
    env: &Env,
    governor: &Address,
    scope: &BytesN<32>,
    contract: &Address,
    network_id: &BytesN<32>,
    abi_version: u32,
    capabilities: u32,
    activation_ledger: u32,
    supersedes: Option<Address>,
    intent_hash: BytesN<32>,
) -> RegistryEntry {
    RegistryEntry {
        scope: scope.clone(),
        contract: contract.clone(),
        network_id: network_id.clone(),
        abi_version,
        capabilities,
        activation_ledger,
        status: EntryStatus::Active,
        supersedes,
        superseded_by: None,
        registered_by: governor.clone(),
        registered_ledger: env.ledger().sequence(),
        intent_hash,
    }
}

fn store_new_entry(env: &Env, entry: &RegistryEntry) -> Result<(), Error> {
    let count: u32 = env.storage().instance().get(&DataKey::Count).unwrap_or(0);
    if count >= MAX_ENTRIES {
        return Err(Error::CapExceeded);
    }
    let hist_key = DataKey::History(entry.scope.clone());
    let mut history: Vec<Address> = env.storage().persistent().get(&hist_key).unwrap_or(Vec::new(env));
    if history.len() >= MAX_HISTORY_PER_SCOPE {
        return Err(Error::CapExceeded);
    }
    history.push_back(entry.contract.clone());
    env.storage().persistent().set(&hist_key, &history);
    env.storage().persistent().extend_ttl(&hist_key, TTL_MIN, TTL_MAX);
    let key = DataKey::Entry(entry.contract.clone());
    env.storage().persistent().set(&key, entry);
    env.storage().persistent().extend_ttl(&key, TTL_MIN, TTL_MAX);
    env.storage().instance().set(&DataKey::Count, &(count + 1));
    env.storage().instance().extend_ttl(TTL_MIN, TTL_MAX);
    Ok(())
}
