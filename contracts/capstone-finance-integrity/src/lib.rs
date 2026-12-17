#![no_std]
//! Fee ceilings, reconciliation commitments, dust handling and reproducibility manifests.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, xdr::ToXdr, Address, Bytes,
    BytesN, Env, IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const BPS: i128 = 10_000;
pub const MAX_SPLITS: u32 = 16;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    FeePolicy(Address),
    Intent(BytesN<32>),
    Ledger(BytesN<32>, Address),
    Entry(BytesN<32>, Address, BytesN<32>),
    Manifest(BytesN<32>, u32),
    Latest(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeePolicy {
    pub version: u32,
    pub max_bps: u32,
    pub fee_recipient: Address,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Intent {
    pub payer: Address,
    pub recipient: Address,
    pub fee_recipient: Address,
    pub amount: i128,
    pub fee_cap: i128,
    pub fee_charged: i128,
    pub policy_version: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reconciliation {
    pub count: u32,
    pub head: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    pub source_hash: BytesN<32>,
    pub lockfile_hash: BytesN<32>,
    pub build_hash: BytesN<32>,
    pub dataset_hash: BytesN<32>,
    pub toolchain_hash: BytesN<32>,
    pub output_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verification {
    Current = 1,
    Superseded = 2,
    Altered = 3,
    Unknown = 4,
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
impl CapstoneFinanceIntegrity {
    // ---- Fee caps (#1533) ----

    pub fn set_fee_policy(
        env: Env,
        operator: Address,
        asset: Address,
        max_bps: u32,
        fee_recipient: Address,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        if i128::from(max_bps) > BPS {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::FeePolicy(asset);
        let version = env
            .storage()
            .persistent()
            .get::<_, FeePolicy>(&key)
            .map_or(1, |p| p.version + 1);
        let policy = FeePolicy {
            version,
            max_bps,
            fee_recipient,
        };
        save(&env, &key, &policy);
        Ok(version)
    }

    /// Payer accepts an intent; the fee ceiling is snapshotted and rounds down.
    pub fn accept_intent(
        env: Env,
        payer: Address,
        intent_id: BytesN<32>,
        asset: Address,
        recipient: Address,
        amount: i128,
    ) -> Result<i128, Error> {
        payer.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Intent(intent_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let policy: FeePolicy = load(&env, &DataKey::FeePolicy(asset))?;
        let fee_cap = amount
            .checked_mul(i128::from(policy.max_bps))
            .ok_or(Error::Overflow)?
            / BPS;
        let intent = Intent {
            payer,
            recipient,
            fee_recipient: policy.fee_recipient,
            amount,
            fee_cap,
            fee_charged: 0,
            policy_version: policy.version,
        };
        save(&env, &key, &intent);
        Ok(fee_cap)
    }

    /// Records a fee at settlement and returns the net amount still owed to the recipient.
    pub fn charge_fee(
        env: Env,
        operator: Address,
        intent_id: BytesN<32>,
        fee: i128,
    ) -> Result<i128, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Intent(intent_id.clone());
        let mut intent: Intent = load(&env, &key)?;
        let total = intent.fee_charged.checked_add(fee).ok_or(Error::Overflow)?;
        if fee < 0 || total > intent.fee_cap {
            return Err(Error::CapExceeded);
        }
        intent.fee_charged = total;
        save(&env, &key, &intent);
        env.events()
            .publish((symbol_short!("fee"), intent_id), (fee, total));
        Ok(intent.amount - total)
    }

    // ---- Reconciliation commitments (#1534) ----

    /// Appends one record hash to the chain for a (project, asset) scope.
    pub fn record_entry(
        env: Env,
        operator: Address,
        project_id: BytesN<32>,
        asset: Address,
        entry_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        let marker = DataKey::Entry(project_id.clone(), asset.clone(), entry_hash.clone());
        if env.storage().persistent().has(&marker) {
            return Err(Error::AlreadyExists);
        }
        let key = DataKey::Ledger(project_id, asset);
        let mut state = env
            .storage()
            .persistent()
            .get::<_, Reconciliation>(&key)
            .unwrap_or(Reconciliation {
                count: 0,
                head: BytesN::from_array(&env, &[0; 32]),
            });
        state.head = chain(&env, &state.head, &entry_hash);
        state.count += 1;
        save(&env, &key, &state);
        save(&env, &marker, &true);
        Ok(state.count)
    }

    /// True when `entries`, in order, are the complete history of the scope.
    pub fn verify_complete(
        env: Env,
        project_id: BytesN<32>,
        asset: Address,
        entries: Vec<BytesN<32>>,
    ) -> Result<bool, Error> {
        let state: Reconciliation = load(&env, &DataKey::Ledger(project_id, asset))?;
        let mut head = BytesN::from_array(&env, &[0; 32]);
        for entry in entries.iter() {
            head = chain(&env, &head, &entry);
        }
        Ok(entries.len() == state.count && head == state.head)
    }

    // ---- Settlement dust (#1535) ----

    /// Splits `total` by basis-point weights. Shares below `min_transfer` and
    /// all rounding remainder go to the first (owner) recipient, so nothing is
    /// lost or locked.
    pub fn split_with_dust(
        env: Env,
        total: i128,
        weights_bps: Vec<u32>,
        min_transfer: i128,
    ) -> Result<Vec<i128>, Error> {
        if total < 0 || min_transfer < 0 || weights_bps.is_empty() {
            return Err(Error::InvalidInput);
        }
        if weights_bps.len() > MAX_SPLITS {
            return Err(Error::CapExceeded);
        }
        let mut sum: i128 = 0;
        for w in weights_bps.iter() {
            sum += i128::from(w);
        }
        if sum != BPS {
            return Err(Error::InvalidInput);
        }
        let mut parts = Vec::new(&env);
        let mut assigned: i128 = 0;
        for w in weights_bps.iter() {
            let mut part = total.checked_mul(i128::from(w)).ok_or(Error::Overflow)? / BPS;
            if part < min_transfer {
                part = 0;
            }
            assigned += part;
            parts.push_back(part);
        }
        parts.set(0, parts.get_unchecked(0) + (total - assigned));
        Ok(parts)
    }

    // ---- Reproducibility manifests (#1536) ----

    /// Publishes a new version; earlier versions are kept.
    pub fn publish_manifest(
        env: Env,
        operator: Address,
        output_id: BytesN<32>,
        expected_version: u32,
        manifest: Manifest,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        let latest_key = DataKey::Latest(output_id.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let version = latest + 1;
        save(&env, &DataKey::Manifest(output_id.clone(), version), &manifest);
        save(&env, &latest_key, &version);
        env.events()
            .publish((symbol_short!("manifest"), output_id), version);
        Ok(version)
    }

    pub fn verify_manifest(
        env: Env,
        output_id: BytesN<32>,
        version: u32,
        manifest: Manifest,
    ) -> Verification {
        let stored: Option<Manifest> = env
            .storage()
            .persistent()
            .get(&DataKey::Manifest(output_id.clone(), version));
        let latest: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::Latest(output_id))
            .unwrap_or(0);
        match stored {
            None => Verification::Unknown,
            Some(s) if s != manifest => Verification::Altered,
            Some(_) if version < latest => Verification::Superseded,
            Some(_) => Verification::Current,
        }
    }
}

fn chain(env: &Env, head: &BytesN<32>, entry: &BytesN<32>) -> BytesN<32> {
    let mut data = Bytes::new(env);
    data.append(&head.clone().to_xdr(env));
    data.append(&entry.clone().to_xdr(env));
    env.crypto().sha256(&data).into()
}
