#![no_std]
//! Provenance graph validation, external identifier claims and timestamp batches.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, xdr::ToXdr, Address, Bytes,
    BytesN, Env, IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_PARENTS: u32 = 8;
pub const MAX_DEPTH: u32 = 16;
pub const MAX_PROOF: u32 = 16;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Node(BytesN<32>, BytesN<32>),
    Claim(u32, BytesN<32>),
    Batch(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Node {
    pub content_hash: BytesN<32>,
    pub parents: Vec<BytesN<32>>,
    pub depth: u32,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentifierType {
    Doi = 1,
    Orcid = 2,
    Release = 3,
    Archive = 4,
    SponsorAward = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Claim {
    pub issuer: Address,
    pub output_id: BytesN<32>,
    pub revoked: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Batch {
    pub root: BytesN<32>,
    pub size: u32,
    pub ledger: u32,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProofResult {
    Valid = 1,
    Absent = 2,
    Malformed = 3,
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
impl CapstoneProvenanceAnchors {
    // ---- Provenance DAG (#1541) ----

    /// Parents must already exist in the same tenant and nodes are immutable,
    /// so a cycle cannot be formed.
    pub fn add_node(
        env: Env,
        operator: Address,
        tenant_id: BytesN<32>,
        node_id: BytesN<32>,
        content_hash: BytesN<32>,
        parents: Vec<BytesN<32>>,
    ) -> Result<u32, Error> {
        require_operator(&env, &operator)?;
        if parents.len() > MAX_PARENTS {
            return Err(Error::CapExceeded);
        }
        let key = DataKey::Node(tenant_id.clone(), node_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let mut depth = 0;
        for parent in parents.iter() {
            let node: Node = load(&env, &DataKey::Node(tenant_id.clone(), parent))?;
            depth = depth.max(node.depth + 1);
        }
        if depth > MAX_DEPTH {
            return Err(Error::CapExceeded);
        }
        let node = Node {
            content_hash,
            parents,
            depth,
        };
        save(&env, &key, &node);
        Ok(depth)
    }

    // ---- Identifier claims (#1542) ----

    /// `identifier_hash` is the hash of the external id; a live claim for a
    /// different output conflicts until revoked.
    pub fn claim_identifier(
        env: Env,
        issuer: Address,
        kind: IdentifierType,
        identifier_hash: BytesN<32>,
        output_id: BytesN<32>,
    ) -> Result<(), Error> {
        require_operator(&env, &issuer)?;
        let key = DataKey::Claim(kind as u32, identifier_hash.clone());
        if let Some(existing) = env.storage().persistent().get::<_, Claim>(&key) {
            if !existing.revoked {
                return Err(Error::AlreadyExists);
            }
        }
        let claim = Claim {
            issuer,
            output_id,
            revoked: false,
        };
        save(&env, &key, &claim);
        env.events()
            .publish((symbol_short!("idclaim"), kind), identifier_hash);
        Ok(())
    }

    /// Only the issuing account may revoke its claim.
    pub fn revoke_identifier(
        env: Env,
        kind: IdentifierType,
        identifier_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let key = DataKey::Claim(kind as u32, identifier_hash);
        let mut claim: Claim = load(&env, &key)?;
        claim.issuer.require_auth();
        if claim.revoked {
            return Err(Error::InvalidState);
        }
        claim.revoked = true;
        save(&env, &key, &claim);
        Ok(())
    }

    pub fn identifier_claim(
        env: Env,
        kind: IdentifierType,
        identifier_hash: BytesN<32>,
    ) -> Result<Claim, Error> {
        load(&env, &DataKey::Claim(kind as u32, identifier_hash))
    }

    // ---- Timestamp batches (#1543) ----

    pub fn anchor_batch(
        env: Env,
        operator: Address,
        batch_id: BytesN<32>,
        root: BytesN<32>,
        size: u32,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        if size == 0 || size > 1 << MAX_PROOF {
            return Err(Error::CapExceeded);
        }
        let key = DataKey::Batch(batch_id.clone());
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let batch = Batch {
            root,
            size,
            ledger: env.ledger().sequence(),
        };
        save(&env, &key, &batch);
        env.events()
            .publish((symbol_short!("batch"), batch_id), size);
        Ok(())
    }

    /// Positional Merkle proof: `index` selects the side at each level, so
    /// duplicate leaves are distinct positions.
    pub fn verify_inclusion(
        env: Env,
        batch_id: BytesN<32>,
        leaf: BytesN<32>,
        index: u32,
        proof: Vec<BytesN<32>>,
    ) -> Result<ProofResult, Error> {
        let batch: Batch = load(&env, &DataKey::Batch(batch_id))?;
        let expected_len = u32::BITS - (batch.size - 1).leading_zeros();
        if index >= batch.size || proof.len() != expected_len {
            return Ok(ProofResult::Malformed);
        }
        let mut node = leaf;
        let mut position = index;
        for sibling in proof.iter() {
            node = if position % 2 == 0 {
                hash_pair(&env, &node, &sibling)
            } else {
                hash_pair(&env, &sibling, &node)
            };
            position /= 2;
        }
        Ok(if node == batch.root {
            ProofResult::Valid
        } else {
            ProofResult::Absent
        })
    }
}

pub fn hash_pair(env: &Env, left: &BytesN<32>, right: &BytesN<32>) -> BytesN<32> {
    let mut data = Bytes::new(env);
    data.append(&left.clone().to_xdr(env));
    data.append(&right.clone().to_xdr(env));
    env.crypto().sha256(&data).into()
}
