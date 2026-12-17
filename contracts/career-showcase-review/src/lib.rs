#![no_std]
//! Verified showcase items, resume versions, review requests and accessibility gates.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    IntoVal, TryFromVal, Val,
};

#[cfg(test)]
mod tests;

/// One bit per check in the accessibility issue mask.
pub const ALL_CHECKS: u32 = 0b111_1111;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Operator(Address),
    Item(BytesN<32>),
    Resume(Address, u32),
    ResumeLatest(Address),
    Review(BytesN<32>),
    Accessibility(BytesN<32>),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    pub owner: Address,
    pub role_hash: BytesN<32>,
    pub provenance_hash: BytesN<32>,
    pub license_hash: BytesN<32>,
    pub verifier: Option<Address>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resume {
    pub template: u32,
    pub data_hash: BytesN<32>,
    pub time: u64,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewState {
    Requested = 1,
    Commented = 2,
    Resolved = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Review {
    pub candidate: Address,
    pub reviewer: Address,
    pub scope_hash: BytesN<32>,
    pub deadline: u64,
    pub comment_hash: Option<BytesN<32>>,
    pub state: ReviewState,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Accessibility {
    pub content_hash: BytesN<32>,
    pub issue_mask: u32,
    pub checker: Address,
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
impl CareerShowcaseReview {
    // ---- Showcase items (#1557) ----

    pub fn add_item(env: Env, item_id: BytesN<32>, item: Item) -> Result<(), Error> {
        item.owner.require_auth();
        if item.verifier.is_some() {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Item(item_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        save(&env, &key, &item);
        Ok(())
    }

    /// An operator other than the owner marks the item verified.
    pub fn verify_item(env: Env, verifier: Address, item_id: BytesN<32>) -> Result<(), Error> {
        require_operator(&env, &verifier)?;
        let key = DataKey::Item(item_id.clone());
        let mut item: Item = load(&env, &key)?;
        if item.verifier.is_some() || item.owner == verifier {
            return Err(Error::InvalidState);
        }
        item.verifier = Some(verifier);
        save(&env, &key, &item);
        env.events()
            .publish((symbol_short!("verified"), item_id), item.owner);
        Ok(())
    }

    pub fn item(env: Env, item_id: BytesN<32>) -> Result<Item, Error> {
        load(&env, &DataKey::Item(item_id))
    }

    // ---- Resume versions (#1558) ----

    pub fn publish_resume(
        env: Env,
        candidate: Address,
        expected_version: u32,
        template: u32,
        data_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        candidate.require_auth();
        let latest_key = DataKey::ResumeLatest(candidate.clone());
        let latest: u32 = env.storage().persistent().get(&latest_key).unwrap_or(0);
        if latest != expected_version {
            return Err(Error::VersionConflict);
        }
        let version = latest + 1;
        let resume = Resume {
            template,
            data_hash,
            time: env.ledger().timestamp(),
        };
        save(&env, &DataKey::Resume(candidate, version), &resume);
        save(&env, &latest_key, &version);
        Ok(version)
    }

    pub fn resume(env: Env, candidate: Address, version: u32) -> Result<Resume, Error> {
        load(&env, &DataKey::Resume(candidate, version))
    }

    // ---- Review requests (#1559) ----

    pub fn request_review(
        env: Env,
        candidate: Address,
        review_id: BytesN<32>,
        reviewer: Address,
        scope_hash: BytesN<32>,
        deadline: u64,
    ) -> Result<(), Error> {
        candidate.require_auth();
        if deadline <= env.ledger().timestamp() || reviewer == candidate {
            return Err(Error::InvalidInput);
        }
        let key = DataKey::Review(review_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyExists);
        }
        let review = Review {
            candidate,
            reviewer,
            scope_hash,
            deadline,
            comment_hash: None,
            state: ReviewState::Requested,
        };
        save(&env, &key, &review);
        Ok(())
    }

    pub fn comment_review(
        env: Env,
        review_id: BytesN<32>,
        comment_hash: BytesN<32>,
    ) -> Result<(), Error> {
        let key = DataKey::Review(review_id);
        let mut review: Review = load(&env, &key)?;
        review.reviewer.require_auth();
        if review.state == ReviewState::Resolved {
            return Err(Error::InvalidState);
        }
        if env.ledger().timestamp() > review.deadline {
            return Err(Error::Expired);
        }
        review.comment_hash = Some(comment_hash);
        review.state = ReviewState::Commented;
        save(&env, &key, &review);
        Ok(())
    }

    pub fn resolve_review(env: Env, review_id: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Review(review_id);
        let mut review: Review = load(&env, &key)?;
        review.candidate.require_auth();
        if review.state != ReviewState::Commented {
            return Err(Error::InvalidState);
        }
        review.state = ReviewState::Resolved;
        save(&env, &key, &review);
        Ok(())
    }

    // ---- Accessibility gate (#1560) ----

    /// An off-chain checker (operator) attests the result for exact content.
    pub fn record_accessibility(
        env: Env,
        checker: Address,
        portfolio_id: BytesN<32>,
        content_hash: BytesN<32>,
        issue_mask: u32,
    ) -> Result<(), Error> {
        require_operator(&env, &checker)?;
        if issue_mask > ALL_CHECKS {
            return Err(Error::InvalidInput);
        }
        let result = Accessibility {
            content_hash,
            issue_mask,
            checker,
            time: env.ledger().timestamp(),
        };
        save(&env, &DataKey::Accessibility(portfolio_id), &result);
        Ok(())
    }

    pub fn publishable(env: Env, portfolio_id: BytesN<32>, content_hash: BytesN<32>) -> bool {
        env.storage()
            .persistent()
            .get::<_, Accessibility>(&DataKey::Accessibility(portfolio_id))
            .is_some_and(|r| r.content_hash == content_hash && r.issue_mask == 0)
    }
}
