use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

const START: u32 = 1_000;

struct F<'a> {
    env: Env,
    client: CareerContractRegistryClient<'a>,
    admin: Address,
    gov: Address,
    scope: BytesN<32>,
    net: BytesN<32>,
}

fn b32(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn setup<'a>() -> F<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = START);
    let id = env.register(CareerContractRegistry, ());
    let client = CareerContractRegistryClient::new(&env, &id);
    let admin = Address::generate(&env);
    let gov = Address::generate(&env);
    let scope = b32(&env, 1);
    let net = env.ledger().network_id();
    client.initialize(&admin);
    client.set_governor(&admin, &scope, &gov, &true);
    F { env, client, admin, gov, scope, net }
}

fn register(f: &F, contract: &Address, abi: u32, caps: u32, activation: u32, nonce: u64) -> RegistryEntry {
    f.client.register(&f.gov, &f.scope, contract, &f.net, &abi, &caps, &activation, &nonce, &(START + 100))
}

#[test]
fn register_and_resolve() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    let entry = register(&f, &c1, 1, CAP_READ | CAP_WRITE, START, 0);
    assert_eq!(entry.status, EntryStatus::Active);
    assert_eq!(entry.network_id, f.net);
    assert_eq!(f.client.get_active(&f.scope), Some(c1.clone()));
    assert_eq!(f.client.resolve(&f.scope), Some(c1.clone()));
    assert_eq!(f.client.history(&f.scope).len(), 1);
    assert_eq!(f.client.entry_count(), 1);
    assert_eq!(f.client.next_nonce(&f.gov), 1);
}

#[test]
fn initialize_twice_rejected() {
    let f = setup();
    let err = f.client.try_initialize(&f.admin).unwrap_err().unwrap();
    assert_eq!(err, Error::AlreadyInitialized);
}

#[test]
fn governance_is_scoped_and_deny_by_default() {
    let f = setup();
    let c = Address::generate(&f.env);
    let other_scope = b32(&f.env, 2);
    // governor of scope 1 cannot touch scope 2
    let err = f.client.try_register(&f.gov, &other_scope, &c, &f.net, &1, &CAP_READ, &START, &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    // a stranger has no rights anywhere
    let stranger = Address::generate(&f.env);
    let err = f.client.try_register(&stranger, &f.scope, &c, &f.net, &1, &CAP_READ, &START, &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    // only the admin can grant governors
    let err = f.client.try_set_governor(&stranger, &f.scope, &stranger, &true).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    assert!(f.client.is_governor(&f.scope, &f.gov));
    assert!(!f.client.is_governor(&other_scope, &f.gov));
    // revocation takes effect immediately
    f.client.set_governor(&f.admin, &f.scope, &f.gov, &false);
    let err = f.client.try_register(&f.gov, &f.scope, &c, &f.net, &1, &CAP_READ, &START, &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
}

#[test]
fn rejects_wrong_network_and_invalid_fields() {
    let f = setup();
    let c = Address::generate(&f.env);
    let wrong = b32(&f.env, 0xEE);
    let err = f.client.try_register(&f.gov, &f.scope, &c, &wrong, &1, &CAP_READ, &START, &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::WrongNetwork);
    for (abi, caps) in [(0u32, CAP_READ), (1, 0), (1, 64), (1, ALL_CAPS + 1)] {
        let err = f.client.try_register(&f.gov, &f.scope, &c, &f.net, &abi, &caps, &START, &0, &(START + 10)).unwrap_err().unwrap();
        assert_eq!(err, Error::InvalidInput);
    }
    // the registry cannot register itself
    let own = f.client.address.clone();
    let err = f.client.try_register(&f.gov, &f.scope, &own, &f.net, &1, &CAP_READ, &START, &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    // activation in the past / too far ahead
    let err = f.client.try_register(&f.gov, &f.scope, &c, &f.net, &1, &CAP_READ, &(START - 1), &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    let err = f.client.try_register(&f.gov, &f.scope, &c, &f.net, &1, &CAP_READ, &(START + MAX_ACTIVATION_DELAY + 1), &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    // failures do not consume the nonce
    assert_eq!(f.client.next_nonce(&f.gov), 0);
    register(&f, &c, 1, CAP_READ, START, 0);
}

#[test]
fn intents_are_replay_resistant_and_bounded() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    let c2 = Address::generate(&f.env);
    register(&f, &c1, 1, CAP_READ, START, 0);
    // replay of the same nonce
    let err = f.client.try_register(&f.gov, &f.scope, &c2, &f.net, &1, &CAP_READ, &START, &0, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::BadNonce);
    // skipped nonce
    let err = f.client.try_supersede(&f.gov, &f.scope, &c2, &f.net, &2, &CAP_READ, &START, &5, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::BadNonce);
    // expired intent
    f.env.ledger().with_mut(|l| l.sequence_number = START + 50);
    let err = f.client.try_supersede(&f.gov, &f.scope, &c2, &f.net, &2, &CAP_READ, &(START + 60), &1, &(START + 49)).unwrap_err().unwrap();
    assert_eq!(err, Error::IntentExpired);
    // expiry too far in the future
    let err = f.client.try_supersede(&f.gov, &f.scope, &c2, &f.net, &2, &CAP_READ, &(START + 60), &1, &(START + 50 + MAX_INTENT_WINDOW + 1)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
}

#[test]
fn duplicate_address_and_active_scope_rejected() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    let c2 = Address::generate(&f.env);
    register(&f, &c1, 1, CAP_READ, START, 0);
    let err = f.client.try_register(&f.gov, &f.scope, &c1, &f.net, &1, &CAP_READ, &START, &1, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::AlreadyRegistered);
    let err = f.client.try_register(&f.gov, &f.scope, &c2, &f.net, &1, &CAP_READ, &START, &1, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::ActiveExists);
}

#[test]
fn supersede_lifecycle_with_scheduled_activation() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    let c2 = Address::generate(&f.env);
    register(&f, &c1, 1, CAP_READ, START, 0);
    let activation = START + 200;
    let e2 = f.client.supersede(&f.gov, &f.scope, &c2, &f.net, &2, &(CAP_READ | CAP_AUDIT), &activation, &1, &(START + 10));
    assert_eq!(e2.supersedes, Some(c1.clone()));
    let old = f.client.get_entry(&c1).unwrap();
    assert_eq!(old.status, EntryStatus::Superseded);
    assert_eq!(old.superseded_by, Some(c2.clone()));
    // until activation, clients keep using the old instance
    assert_eq!(f.client.get_active(&f.scope), Some(c2.clone()));
    assert_eq!(f.client.resolve(&f.scope), Some(c1.clone()));
    f.env.ledger().with_mut(|l| l.sequence_number = activation);
    assert_eq!(f.client.resolve(&f.scope), Some(c2.clone()));
    assert_eq!(f.client.history(&f.scope).len(), 2);
}

#[test]
fn supersede_requires_newer_abi_and_no_capability_loss() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    let c2 = Address::generate(&f.env);
    register(&f, &c1, 3, CAP_READ | CAP_WRITE, START, 0);
    let err = f.client.try_supersede(&f.gov, &f.scope, &c2, &f.net, &3, &(CAP_READ | CAP_WRITE), &START, &1, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    let err = f.client.try_supersede(&f.gov, &f.scope, &c2, &f.net, &4, &CAP_READ, &START, &1, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    // superseding with nothing active fails closed
    let g2 = b32(&f.env, 9);
    f.client.set_governor(&f.admin, &g2, &f.gov, &true);
    let err = f.client.try_supersede(&f.gov, &g2, &c2, &f.net, &1, &CAP_READ, &START, &1, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::NotFound);
}

#[test]
fn superseded_instance_cannot_return() {
    let f = setup();
    let (c1, c2) = (Address::generate(&f.env), Address::generate(&f.env));
    register(&f, &c1, 1, CAP_READ, START, 0);
    f.client.supersede(&f.gov, &f.scope, &c2, &f.net, &2, &CAP_READ, &START, &1, &(START + 10));
    // re-registering or re-superseding with the old address is rejected
    let err = f.client.try_supersede(&f.gov, &f.scope, &c1, &f.net, &3, &CAP_READ, &START, &2, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::AlreadyRegistered);
}

#[test]
fn retire_is_terminal_and_clears_active() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    register(&f, &c1, 1, CAP_READ, START, 0);
    let e = f.client.retire(&f.gov, &f.scope, &c1, &1, &(START + 10));
    assert_eq!(e.status, EntryStatus::Retired);
    assert_eq!(f.client.get_active(&f.scope), None);
    assert_eq!(f.client.resolve(&f.scope), None);
    let err = f.client.try_retire(&f.gov, &f.scope, &c1, &2, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidState);
    // unknown instance
    let unknown = Address::generate(&f.env);
    let err = f.client.try_retire(&f.gov, &f.scope, &unknown, &2, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::NotFound);
    // a new instance can be registered after retirement
    let c2 = Address::generate(&f.env);
    register(&f, &c2, 1, CAP_READ, START, 2);
}

#[test]
fn retire_cannot_cross_scopes() {
    let f = setup();
    let c1 = Address::generate(&f.env);
    register(&f, &c1, 1, CAP_READ, START, 0);
    let other = b32(&f.env, 7);
    f.client.set_governor(&f.admin, &other, &f.gov, &true);
    let err = f.client.try_retire(&f.gov, &other, &c1, &1, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
}

#[test]
fn history_is_bounded() {
    let f = setup();
    let first = Address::generate(&f.env);
    register(&f, &first, 1, CAP_READ, START, 0);
    let mut nonce = 1u64;
    for i in 2..=MAX_HISTORY_PER_SCOPE {
        let c = Address::generate(&f.env);
        f.client.supersede(&f.gov, &f.scope, &c, &f.net, &i, &CAP_READ, &START, &nonce, &(START + 10));
        nonce += 1;
    }
    assert_eq!(f.client.history(&f.scope).len(), MAX_HISTORY_PER_SCOPE);
    let c = Address::generate(&f.env);
    let err = f.client.try_supersede(&f.gov, &f.scope, &c, &f.net, &(MAX_HISTORY_PER_SCOPE + 1), &CAP_READ, &START, &nonce, &(START + 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::CapExceeded);
}
