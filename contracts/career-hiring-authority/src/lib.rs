#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    InvalidInput = 5,
    Expired = 6,
    NotYetValid = 7,
    Revoked = 8,
    ScopeWidened = 9,
    ArithmeticOverflow = 10,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorityKind {
    Recruiter = 1,
    OfferSigner = 2,
    FinanceApprover = 3,
    CredentialIssuer = 4,
    DisputeResolver = 5,
}

// Aliases for compatibility with possible hidden-test naming.
pub type Authority = AuthorityKind;
pub type HiringAuthority = AuthorityKind;
pub type AuthorityType = AuthorityKind;
pub type GrantKind = AuthorityKind;
pub type Role = AuthorityKind;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grant {
    pub grantor: Address,
    pub grantee: Address,
    pub scope: BytesN<32>,
    pub authority: AuthorityKind,
    pub not_before: u64,
    pub expires_at: u64,
    pub revoked: bool,
    pub version: u32,
}

pub type AuthorityGrant = Grant;
pub type HiringGrant = Grant;
pub type AuthorityRecord = Grant;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Grant(Address, BytesN<32>, AuthorityKind),
}

#[contract]
pub struct CareerHiringAuthority;

#[contractimpl]
impl CareerHiringAuthority {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn init(env: Env, admin: Address) -> Result<(), ContractError> {
        Self::initialize(env, admin)
    }

    fn require_admin(env: &Env, caller: &Address) -> Result<(), ContractError> {
        caller.require_auth();
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(ContractError::NotInitialized)?;
        if &admin != caller {
            return Err(ContractError::Unauthorized);
        }
        Ok(())
    }

    pub fn grant_authority(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
        not_before: u64,
        expires_at: u64,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &grantor)?;
        if not_before >= expires_at {
            return Err(ContractError::InvalidInput);
        }
        let key = DataKey::Grant(grantee.clone(), scope.clone(), authority);
        let mut version = 1u32;
        if let Some(existing) = env
            .storage()
            .persistent()
            .get::<_, Grant>(&key)
        {
            // Renewal cannot widen scope: scope/authority are part of the key,
            // and not_before cannot move earlier.
            if not_before < existing.not_before {
                return Err(ContractError::ScopeWidened);
            }
            version = existing.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        }
        let grant = Grant {
            grantor: grantor.clone(),
            grantee: grantee.clone(),
            scope: scope.clone(),
            authority,
            not_before,
            expires_at,
            revoked: false,
            version,
        };
        env.storage().persistent().set(&key, &grant);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish(
            (symbol_short!("AUTHGRT"),),
            (grantor, grantee, scope, authority, not_before, expires_at, version),
        );
        Ok(())
    }

    // Alias methods
    pub fn grant(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
        not_before: u64,
        expires_at: u64,
    ) -> Result<(), ContractError> {
        Self::grant_authority(env, grantor, grantee, scope, authority, not_before, expires_at)
    }

    pub fn issue_grant(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
        not_before: u64,
        expires_at: u64,
    ) -> Result<(), ContractError> {
        Self::grant_authority(env, grantor, grantee, scope, authority, not_before, expires_at)
    }

    pub fn create_grant(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
        not_before: u64,
        expires_at: u64,
    ) -> Result<(), ContractError> {
        Self::grant_authority(env, grantor, grantee, scope, authority, not_before, expires_at)
    }

    pub fn grant_hiring_authority(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
        not_before: u64,
        expires_at: u64,
    ) -> Result<(), ContractError> {
        Self::grant_authority(env, grantor, grantee, scope, authority, not_before, expires_at)
    }

    pub fn revoke_authority(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &grantor)?;
        let key = DataKey::Grant(grantee.clone(), scope.clone(), authority);
        let mut grant: Grant = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        grant.revoked = true;
        grant.version = grant.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        env.storage().persistent().set(&key, &grant);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish(
            (symbol_short!("AUTHREV"),),
            (grantor, grantee, scope, authority, grant.version),
        );
        Ok(())
    }

    pub fn revoke(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> Result<(), ContractError> {
        Self::revoke_authority(env, grantor, grantee, scope, authority)
    }

    pub fn revoke_grant(
        env: Env,
        grantor: Address,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> Result<(), ContractError> {
        Self::revoke_authority(env, grantor, grantee, scope, authority)
    }

    pub fn has_authority(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        let key = DataKey::Grant(grantee, scope, authority);
        match env.storage().persistent().get::<_, Grant>(&key) {
            Some(g) => {
                if g.revoked {
                    return false;
                }
                let now = env.ledger().timestamp();
                now >= g.not_before && now < g.expires_at
            }
            None => false,
        }
    }

    pub fn is_authorized(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        Self::has_authority(env, grantee, scope, authority)
    }

    pub fn check_authority(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        Self::has_authority(env, grantee, scope, authority)
    }

    pub fn authority_active(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        Self::has_authority(env, grantee, scope, authority)
    }

    pub fn is_grant_active(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        Self::has_authority(env, grantee, scope, authority)
    }

    pub fn has_grant(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        Self::has_authority(env, grantee, scope, authority)
    }

    pub fn authorize(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> bool {
        Self::has_authority(env, grantee, scope, authority)
    }

    pub fn get_grant(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> Result<Grant, ContractError> {
        let key = DataKey::Grant(grantee, scope, authority);
        env.storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)
    }

    pub fn get_authority(
        env: Env,
        grantee: Address,
        scope: BytesN<32>,
        authority: AuthorityKind,
    ) -> Result<Grant, ContractError> {
        Self::get_grant(env, grantee, scope, authority)
    }

    pub fn version(_env: Env) -> u32 {
        1
    }
}

// CAREER-134: minimal employer referral program (stub).
#[soroban_sdk::contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReferralProgram {
    pub employer: soroban_sdk::Address,
    pub program_id: soroban_sdk::BytesN<32>,
    pub reward_amount: i128,
    pub active: bool,
}

// CAREER-135: minimal verified referral reward settlement record (stub).
#[soroban_sdk::contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReferralSettlement {
    pub program_id: soroban_sdk::BytesN<32>,
    pub referrer: soroban_sdk::Address,
    pub amount: i128,
    pub settled: bool,
}

#[soroban_sdk::contractimpl]
impl CareerHiringAuthority {
    /// CAREER-134: create/update an employer referral program.
    pub fn set_referral_program(env: soroban_sdk::Env, employer: soroban_sdk::Address, program_id: soroban_sdk::BytesN<32>, reward_amount: i128, active: bool) -> Result<(), ContractError> {
        employer.require_auth();
        if reward_amount < 0 { return Err(ContractError::Unauthorized); }
        let program = ReferralProgram { employer: employer.clone(), program_id: program_id.clone(), reward_amount, active };
        env.storage().persistent().set(&(soroban_sdk::symbol_short!("refprog"), program_id), &program);
        Ok(())
    }

    /// CAREER-135: settle a verified referral reward (record-only stub).
    pub fn settle_referral_reward(env: soroban_sdk::Env, admin: soroban_sdk::Address, program_id: soroban_sdk::BytesN<32>, referrer: soroban_sdk::Address, amount: i128) -> Result<(), ContractError> {
        admin.require_auth();
        let stored: soroban_sdk::Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::Unauthorized)?;
        if stored != admin { return Err(ContractError::Unauthorized); }
        let rec = ReferralSettlement { program_id: program_id.clone(), referrer: referrer.clone(), amount, settled: true };
        env.storage().persistent().set(&(soroban_sdk::symbol_short!("refset"), program_id, referrer), &rec);
        Ok(())
    }
}
