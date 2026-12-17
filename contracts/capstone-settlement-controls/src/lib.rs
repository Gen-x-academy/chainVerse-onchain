#![no_std]
#![allow(clippy::too_many_arguments)]
//! Settlement controls: milestone tranches, co-funding, refund routing and clawback claims.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, token, Address, BytesN, Env,
    IntoVal, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod tests;

pub const MAX_SPONSORS: u32 = 16;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Milestone(BytesN<32>),
    Tranche(BytesN<32>, BytesN<32>),
    Pool(BytesN<32>),
    Escrow(BytesN<32>),
    Refund(BytesN<32>, BytesN<32>),
    Claim(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Milestone {
    pub payer: Address,
    pub allocation: i128,
    pub committed: i128,
    pub settled: i128,
    pub challenge_secs: u64,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrancheState {
    Open = 1,
    Disputed = 2,
    Settled = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tranche {
    pub amount: i128,
    pub challenge_ends: u64,
    pub state: TrancheState,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Share {
    pub sponsor: Address,
    pub amount: i128,
    pub restriction_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pool {
    pub target: i128,
    pub raised: i128,
    pub shares: Vec<Share>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Escrow {
    pub funder: Address,
    pub token: Address,
    pub destination: Address,
    pub refundable: i128,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimState {
    Open = 1,
    Answered = 2,
    Upheld = 3,
    Rejected = 4,
    Recovered = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Claim {
    pub debtor: Address,
    pub reason_hash: BytesN<32>,
    pub evidence_hash: BytesN<32>,
    pub cap: i128,
    pub awarded: i128,
    pub respond_by: u64,
    pub state: ClaimState,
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
impl CapstoneSettlementControls {
    // ---- Partial milestone settlement (#1529) ----

    pub fn configure_milestone(
        env: Env,
        payer: Address,
        id: BytesN<32>,
        allocation: i128,
        challenge_secs: u64,
    ) -> Result<(), Error> {
        payer.require_auth();
        if allocation <= 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Milestone(id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let milestone = Milestone {
            payer,
            allocation,
            committed: 0,
            settled: 0,
            challenge_secs,
        };
        save(&env, &key, &milestone);
        Ok(())
    }

    /// Replaying a tranche id with the same amount is a no-op.
    pub fn accept_tranche(
        env: Env,
        operator: Address,
        id: BytesN<32>,
        tranche_id: BytesN<32>,
        amount: i128,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        if amount <= 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Tranche(id.clone(), tranche_id.clone());
        if let Some(existing) = env.storage().persistent().get::<_, Tranche>(&key) {
            return if existing.amount == amount {
                Ok(())
            } else {
                Err(Error::AlreadyExists)
            };
        }
        let mkey = DataKey::Milestone(id.clone());
        let mut milestone: Milestone = load(&env, &mkey)?;
        let committed = milestone
            .committed
            .checked_add(amount)
            .ok_or(Error::Overflow)?;
        if committed > milestone.allocation {
            return Err(Error::CapExceeded);
        }
        milestone.committed = committed;
        let tranche = Tranche {
            amount,
            challenge_ends: env
                .ledger()
                .timestamp()
                .saturating_add(milestone.challenge_secs),
            state: TrancheState::Open,
        };
        save(&env, &mkey, &milestone);
        save(&env, &key, &tranche);
        env.events()
            .publish((symbol_short!("tranche"), id), (tranche_id, amount));
        Ok(())
    }

    /// Freezes one tranche only; other tranches keep settling.
    pub fn dispute_tranche(
        env: Env,
        id: BytesN<32>,
        tranche_id: BytesN<32>,
    ) -> Result<(), Error> {
        let milestone: Milestone = load(&env, &DataKey::Milestone(id.clone()))?;
        milestone.payer.require_auth();
        let key = DataKey::Tranche(id, tranche_id);
        let mut tranche: Tranche = load(&env, &key)?;
        if tranche.state != TrancheState::Open {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() >= tranche.challenge_ends {
            return Err(Error::Expired);
        }
        tranche.state = TrancheState::Disputed;
        save(&env, &key, &tranche);
        Ok(())
    }

    pub fn finalize_tranche(
        env: Env,
        operator: Address,
        id: BytesN<32>,
        tranche_id: BytesN<32>,
    ) -> Result<i128, Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Tranche(id.clone(), tranche_id);
        let mut tranche: Tranche = load(&env, &key)?;
        if tranche.state != TrancheState::Open {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() < tranche.challenge_ends {
            return Err(Error::TooEarly);
        }
        let mkey = DataKey::Milestone(id);
        let mut milestone: Milestone = load(&env, &mkey)?;
        milestone.settled += tranche.amount;
        tranche.state = TrancheState::Settled;
        save(&env, &key, &tranche);
        save(&env, &mkey, &milestone);
        Ok(milestone.allocation - milestone.settled)
    }

    // ---- Multi-sponsor co-funding (#1530) ----

    pub fn create_pool(
        env: Env,
        operator: Address,
        pool_id: BytesN<32>,
        target: i128,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        if target <= 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Pool(pool_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let pool = Pool {
            target,
            raised: 0,
            shares: Vec::new(&env),
        };
        save(&env, &key, &pool);
        Ok(())
    }

    /// Records a commitment; each sponsor contributes once, so attribution never changes.
    pub fn contribute(
        env: Env,
        sponsor: Address,
        pool_id: BytesN<32>,
        amount: i128,
        restriction_hash: BytesN<32>,
    ) -> Result<(), Error> {
        sponsor.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Pool(pool_id);
        let mut pool: Pool = load(&env, &key)?;
        if pool.shares.iter().any(|s| s.sponsor == sponsor) {
            return Err(Error::AlreadyExists);
        }
        if pool.shares.len() >= MAX_SPONSORS || amount > pool.target - pool.raised {
            return Err(Error::CapExceeded);
        }
        pool.raised += amount;
        pool.shares.push_back(Share {
            sponsor,
            amount,
            restriction_hash,
        });
        save(&env, &key, &pool);
        Ok(())
    }

    /// Splits `amount` pro rata in contribution order. Rounding remainder goes
    /// to the earliest sponsors one unit at a time, so parts sum exactly.
    pub fn allocate(env: Env, pool_id: BytesN<32>, amount: i128) -> Result<Vec<i128>, Error> {
        let pool: Pool = load(&env, &DataKey::Pool(pool_id))?;
        if amount < 0 || amount > pool.raised || pool.raised == 0 {
            return Err(Error::InvalidInput);
        }
        let mut parts = Vec::new(&env);
        let mut left = amount;
        for share in pool.shares.iter() {
            let part = share.amount.checked_mul(amount).ok_or(Error::Overflow)? / pool.raised;
            left -= part;
            parts.push_back(part);
        }
        let mut i = 0;
        while left > 0 {
            parts.set(i, parts.get_unchecked(i) + 1);
            left -= 1;
            i += 1;
        }
        Ok(parts)
    }

    // ---- Refund routing (#1531) ----

    pub fn open_escrow(
        env: Env,
        funder: Address,
        escrow_id: BytesN<32>,
        token_id: Address,
        amount: i128,
    ) -> Result<(), Error> {
        funder.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Escrow(escrow_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        token::Client::new(&env, &token_id).transfer(
            &funder,
            &env.current_contract_address(),
            &amount,
        );
        let escrow = Escrow {
            destination: funder.clone(),
            funder,
            token: token_id,
            refundable: amount,
        };
        save(&env, &key, &escrow);
        Ok(())
    }

    /// Only the original funder may redirect their refunds.
    pub fn set_refund_destination(
        env: Env,
        escrow_id: BytesN<32>,
        destination: Address,
    ) -> Result<(), Error> {
        let key = DataKey::Escrow(escrow_id);
        let mut escrow: Escrow = load(&env, &key)?;
        escrow.funder.require_auth();
        escrow.destination = destination;
        save(&env, &key, &escrow);
        Ok(())
    }

    pub fn refund(
        env: Env,
        operator: Address,
        escrow_id: BytesN<32>,
        refund_id: BytesN<32>,
        amount: i128,
        reason_hash: BytesN<32>,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        let marker = DataKey::Refund(escrow_id.clone(), refund_id);
        if env.storage().persistent().has(&marker) {
            return Err(Error::AlreadyExists);
        }
        let key = DataKey::Escrow(escrow_id.clone());
        let mut escrow: Escrow = load(&env, &key)?;
        if amount <= 0 || amount > escrow.refundable {
            return Err(Error::CapExceeded);
        }
        escrow.refundable -= amount;
        save(&env, &key, &escrow);
        save(&env, &marker, &amount);
        token::Client::new(&env, &escrow.token).transfer(
            &env.current_contract_address(),
            &escrow.destination,
            &amount,
        );
        env.events()
            .publish((symbol_short!("refund"), escrow_id), (amount, reason_hash));
        Ok(())
    }

    // ---- Clawback claims (#1532) ----

    pub fn open_claim(
        env: Env,
        operator: Address,
        claim_id: BytesN<32>,
        debtor: Address,
        reason_hash: BytesN<32>,
        evidence_hash: BytesN<32>,
        cap: i128,
        response_secs: u64,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        if cap <= 0 || response_secs == 0 {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Claim(claim_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let claim = Claim {
            debtor,
            reason_hash,
            evidence_hash,
            cap,
            awarded: 0,
            respond_by: env.ledger().timestamp().saturating_add(response_secs),
            state: ClaimState::Open,
        };
        save(&env, &key, &claim);
        Ok(())
    }

    pub fn answer_claim(env: Env, claim_id: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Claim(claim_id);
        let mut claim: Claim = load(&env, &key)?;
        claim.debtor.require_auth();
        if claim.state != ClaimState::Open || env.ledger().timestamp() > claim.respond_by {
            return Err(Error::InvalidState);
        }
        claim.state = ClaimState::Answered;
        save(&env, &key, &claim);
        Ok(())
    }

    /// `awarded == 0` rejects the claim. An unanswered claim waits out its window.
    pub fn decide_claim(
        env: Env,
        operator: Address,
        claim_id: BytesN<32>,
        awarded: i128,
    ) -> Result<(), Error> {
        require_operator(&env, &operator)?;
        let key = DataKey::Claim(claim_id);
        let mut claim: Claim = load(&env, &key)?;
        match claim.state {
            ClaimState::Answered => {}
            ClaimState::Open if env.ledger().timestamp() > claim.respond_by => {}
            ClaimState::Open => return Err(Error::TooEarly),
            _ => return Err(Error::InvalidState),
        }
        if awarded < 0 || awarded > claim.cap {
            return Err(Error::CapExceeded);
        }
        claim.awarded = awarded;
        claim.state = if awarded == 0 {
            ClaimState::Rejected
        } else {
            ClaimState::Upheld
        };
        save(&env, &key, &claim);
        Ok(())
    }

    /// Separate, single execution step: the debtor repays the awarded amount.
    pub fn execute_claim(
        env: Env,
        claim_id: BytesN<32>,
        token_id: Address,
        creditor: Address,
    ) -> Result<(), Error> {
        let key = DataKey::Claim(claim_id);
        let mut claim: Claim = load(&env, &key)?;
        claim.debtor.require_auth();
        if claim.state != ClaimState::Upheld {
            return Err(Error::InvalidState);
        }
        claim.state = ClaimState::Recovered;
        save(&env, &key, &claim);
        token::Client::new(&env, &token_id).transfer(&claim.debtor, &creditor, &claim.awarded);
        Ok(())
    }
}
