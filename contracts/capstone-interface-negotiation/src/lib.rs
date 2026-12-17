#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env, Symbol, Vec};

const PERSISTENT_LIFETIME_THRESHOLD: u32 = 518_400;
const PERSISTENT_BUMP_AMOUNT: u32 = 2_592_000;
const MAX_CAPABILITIES: u32 = 16;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    InvalidInput = 4,
    NotFound = 5,
    IncompatibleVersion = 6,
    UnsupportedVersion = 7,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InterfaceProfile {
    pub tenant_id: BytesN<32>,
    pub service_key: Symbol,
    pub contract_address: Address,
    pub min_supported_version: u32,
    pub max_supported_version: u32,
    pub capability_flags: Vec<Symbol>,
    pub active: bool,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Governor(BytesN<32>, Address),
    Profile(BytesN<32>, Symbol, Address),
}

#[contract]
pub struct CapstoneInterfaceNegotiation;

#[contractimpl]
impl CapstoneInterfaceNegotiation {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        Ok(())
    }

    pub fn set_governor(
        env: Env,
        tenant_id: BytesN<32>,
        governor: Address,
        approved: bool,
    ) -> Result<(), ContractError> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(ContractError::NotInitialized)?;
        admin.require_auth();
        let key = DataKey::Governor(tenant_id.clone(), governor.clone());
        env.storage().persistent().set(&key, &approved);
        env.storage().persistent().extend_ttl(&key, PERSISTENT_LIFETIME_THRESHOLD, PERSISTENT_BUMP_AMOUNT);
        env.events().publish((symbol_short!("gov_set"), tenant_id, governor), approved);
        Ok(())
    }

    pub fn publish_interface_profile(
        env: Env,
        tenant_id: BytesN<32>,
        governor: Address,
        service_key: Symbol,
        contract_address: Address,
        min_supported_version: u32,
        max_supported_version: u32,
        capability_flags: Vec<Symbol>,
    ) -> Result<(), ContractError> {
        Self::require_governor(&env, &tenant_id, &governor)?;
        if min_supported_version == 0 || max_supported_version < min_supported_version {
            return Err(ContractError::InvalidInput);
        }
        if capability_flags.len() > MAX_CAPABILITIES {
            return Err(ContractError::InvalidInput);
        }
        let profile = InterfaceProfile {
            tenant_id: tenant_id.clone(),
            service_key: service_key.clone(),
            contract_address: contract_address.clone(),
            min_supported_version,
            max_supported_version,
            capability_flags,
            active: true,
        };
        let key = DataKey::Profile(tenant_id.clone(), service_key.clone(), contract_address.clone());
        env.storage().persistent().set(&key, &profile);
        env.storage().persistent().extend_ttl(&key, PERSISTENT_LIFETIME_THRESHOLD, PERSISTENT_BUMP_AMOUNT);
        env.events().publish(
            (symbol_short!("if_pub"), tenant_id, service_key),
            (contract_address, min_supported_version, max_supported_version),
        );
        Ok(())
    }

    pub fn negotiate_version(
        env: Env,
        tenant_id: BytesN<32>,
        service_key: Symbol,
        contract_address: Address,
        requested_version: u32,
        required_capability: Option<Symbol>,
    ) -> Result<u32, ContractError> {
        let key = DataKey::Profile(tenant_id, service_key, contract_address);
        let profile: InterfaceProfile = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        if !profile.active {
            return Err(ContractError::NotFound);
        }
        if requested_version < profile.min_supported_version || requested_version > profile.max_supported_version {
            return Err(ContractError::UnsupportedVersion);
        }
        if let Some(cap) = required_capability {
            if !Self::has_capability(&profile.capability_flags, &cap) {
                return Err(ContractError::IncompatibleVersion);
            }
        }
        Ok(requested_version)
    }

    pub fn get_profile(
        env: Env,
        tenant_id: BytesN<32>,
        service_key: Symbol,
        contract_address: Address,
    ) -> Result<InterfaceProfile, ContractError> {
        let key = DataKey::Profile(tenant_id, service_key, contract_address);
        env.storage().persistent().get(&key).ok_or(ContractError::NotFound)
    }

    fn has_capability(flags: &Vec<Symbol>, needle: &Symbol) -> bool {
        let mut i = 0;
        while i < flags.len() {
            if flags.get(i).unwrap() == *needle {
                return true;
            }
            i += 1;
        }
        false
    }

    fn require_governor(env: &Env, tenant_id: &BytesN<32>, governor: &Address) -> Result<(), ContractError> {
        governor.require_auth();
        let key = DataKey::Governor(tenant_id.clone(), governor.clone());
        let approved: bool = env.storage().persistent().get(&key).unwrap_or(false);
        if !approved {
            return Err(ContractError::Unauthorized);
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Env, symbol_short, vec};

    fn setup() -> (Env, Address, Address, CapstoneInterfaceNegotiationClient<'static>) {
        let env = Env::default();
        env.mock_all_auths();
        let id = env.register_contract(None, CapstoneInterfaceNegotiation);
        let client = CapstoneInterfaceNegotiationClient::new(&env, &id);
        let admin = Address::generate(&env);
        let gov = Address::generate(&env);
        client.initialize(&admin);
        (env, admin, gov, client)
    }

    #[test]
    fn negotiates_supported_version_and_capability() {
        let (env, _admin, gov, client) = setup();
        let tenant = BytesN::from_array(&env, &[1u8; 32]);
        let svc = symbol_short!("registry");
        let target = Address::generate(&env);
        client.set_governor(&tenant, &gov, &true);
        let caps = vec![&env, symbol_short!("read"), symbol_short!("write")];
        client.publish_interface_profile(&tenant, &gov, &svc, &target, &1, &3, &caps);
        let agreed = client.negotiate_version(&tenant, &svc, &target, &2, &Some(symbol_short!("read")));
        assert_eq!(agreed, 2);
    }

    #[test]
    fn rejects_unsupported_version() {
        let (env, _admin, gov, client) = setup();
        let tenant = BytesN::from_array(&env, &[2u8; 32]);
        let svc = symbol_short!("escrow");
        let target = Address::generate(&env);
        client.set_governor(&tenant, &gov, &true);
        let caps = vec![&env, symbol_short!("read")];
        client.publish_interface_profile(&tenant, &gov, &svc, &target, &2, &2, &caps);
        let res = client.try_negotiate_version(&tenant, &svc, &target, &1, &None);
        assert_eq!(res, Err(Ok(ContractError::UnsupportedVersion)));
    }
}
