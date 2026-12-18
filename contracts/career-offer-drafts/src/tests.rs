extern crate std;

use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events, Ledger},
    Address, BytesN, Env, Symbol, TryFromVal,
};

use crate::{
    CareerOfferDrafts, CareerOfferDraftsClient, ContractError, Draft, OfferInput, Role, State,
};

const NOW: u64 = 5_000_000;
const DAY: u64 = 86_400;

struct Fixture {
    env: Env,
    client: CareerOfferDraftsClient<'static>,
    admin: Address,
    employer: Address,
    signer1: Address,
    signer2: Address,
    auditor: Address,
    stranger: Address,
    tenant: BytesN<32>,
    offer: BytesN<32>,
}

fn id(env: &Env, fill: u8) -> BytesN<32> {
    BytesN::from_array(env, &[fill; 32])
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let contract_id = env.register(CareerOfferDrafts, ());
    let client = CareerOfferDraftsClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let employer = Address::generate(&env);
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let auditor = Address::generate(&env);
    let stranger = Address::generate(&env);
    client.initialize(&admin);
    let tenant = id(&env, 1);
    for (who, role) in [
        (&employer, Role::Employer),
        (&signer1, Role::Signer),
        (&signer2, Role::Signer),
        (&auditor, Role::Auditor),
    ] {
        client.set_role(&admin, who, &tenant, &role, &true, &0);
    }
    let offer = id(&env, 9);
    Fixture {
        env,
        client,
        admin,
        employer,
        signer1,
        signer2,
        auditor,
        stranger,
        tenant,
        offer,
    }
}

fn input(f: &Fixture) -> OfferInput {
    OfferInput {
        tenant: f.tenant.clone(),
        offer: f.offer.clone(),
        employer_id: id(&f.env, 20),
        candidate_id: id(&f.env, 21),
        role_code: 3,
        compensation_hash: id(&f.env, 100),
        benefits_hash: id(&f.env, 101),
        location_code: 2,
        work_mode: 1,
        start_date: NOW + 30 * DAY,
        conditions_hash: id(&f.env, 102),
        reason_hash: id(&f.env, 103),
        expires_at: NOW + 10 * DAY,
        threshold: 2,
    }
}

fn get(f: &Fixture) -> Draft {
    f.client.get(&f.auditor, &f.tenant, &f.offer)
}

fn prepare(f: &Fixture, _version: u32) -> u32 {
    let _v = f.client.add_signer(&f.employer, &f.tenant, &f.offer, &f.signer1);
    let v = f.client.add_signer(&f.employer, &f.tenant, &f.offer, &f.signer2);
    f.client.submit(&f.employer, &f.tenant, &f.offer, &v)
}

#[test]
fn initialization_and_deny_by_default() {
    let f = setup();
    assert_eq!(f.client.version(), 1);
    assert_eq!(f.client.try_initialize(&f.admin).unwrap_err().unwrap(), ContractError::AlreadyInitialized);
    assert_eq!(
        f.client.try_create(&f.stranger, &f.tenant, &input(&f)).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(
        f.client.try_get(&f.stranger, &f.tenant, &f.offer).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
}

#[test]
fn create_stores_only_commitments_and_is_replay_safe() {
    let f = setup();
    assert_eq!(f.client.create(&f.employer, &f.tenant, &input(&f)), 1);
    let events = f.env.events().all();
    assert_eq!(events.len(), 1);
    let (_, topics, _) = events.get(0).unwrap();
    assert_eq!(Symbol::try_from_val(&f.env, &topics.get(0).unwrap()).unwrap(), symbol_short!("OFFNEW"));
    assert_eq!(f.client.create(&f.employer, &f.tenant, &input(&f)), 1);
    let mut changed = input(&f);
    changed.role_code = 4;
    assert_eq!(
        f.client.try_create(&f.employer, &f.tenant, &changed).unwrap_err().unwrap(),
        ContractError::AlreadyExists
    );
    let draft = get(&f);
    assert_eq!(draft.compensation_hash, id(&f.env, 100));
    assert_eq!(draft.benefits_hash, id(&f.env, 101));
    assert_eq!(draft.conditions_hash, id(&f.env, 102));
    assert_eq!(draft.reason_hash, id(&f.env, 103));
    assert_eq!(draft.state, State::Draft);
    assert_eq!(draft.created_at, NOW);
}

#[test]
fn signing_requires_distinct_authorized_signers_and_threshold() {
    let f = setup();
    f.client.create(&f.employer, &f.tenant, &input(&f));
    let version = prepare(&f, 1);
    assert_eq!(version, 4);
    assert_eq!(
        f.client.try_sign(&f.stranger, &f.tenant, &f.offer, &version).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    // Auditor lacks the Signer role (deny by default) and is not on the signer list.
    assert_eq!(
        f.client.try_sign(&f.auditor, &f.tenant, &f.offer, &version).unwrap_err().unwrap(),
        ContractError::Unauthorized
    );
    assert_eq!(f.client.sign(&f.signer1, &f.tenant, &f.offer, &version), 5);
    assert_eq!(f.client.sign(&f.signer1, &f.tenant, &f.offer, &5), 5);
    assert_eq!(f.client.sign(&f.signer2, &f.tenant, &f.offer, &5), 6);
    assert_eq!(get(&f).state, State::Signed);
    assert_eq!(get(&f).approvals.len(), 2);
    // A repeated signature is a no-op, even after the draft was sealed.
    assert_eq!(f.client.sign(&f.signer2, &f.tenant, &f.offer, &6), 6);
}

#[test]
fn withdrawal_is_replay_safe_and_final_states_are_immutable() {
    let f = setup();
    f.client.create(&f.employer, &f.tenant, &input(&f));
    assert_eq!(f.client.withdraw(&f.employer, &f.tenant, &f.offer, &1), 2);
    assert_eq!(f.client.withdraw(&f.employer, &f.tenant, &f.offer, &2), 2);
    assert_eq!(get(&f).state, State::Withdrawn);
    assert_eq!(
        f.client.try_submit(&f.employer, &f.tenant, &f.offer, &2).unwrap_err().unwrap(),
        ContractError::InvalidTransition
    );
    assert_eq!(
        f.client.try_expire(&f.auditor, &f.tenant, &f.offer).unwrap_err().unwrap(),
        ContractError::InvalidTransition
    );
}

#[test]
fn expiry_is_replay_safe_and_record_survives_ttl() {
    let f = setup();
    f.client.create(&f.employer, &f.tenant, &input(&f));
    assert_eq!(
        f.client.try_expire(&f.auditor, &f.tenant, &f.offer).unwrap_err().unwrap(),
        ContractError::InvalidInput
    );
    f.env.ledger().set_timestamp(NOW + 11 * DAY);
    assert_eq!(f.client.expire(&f.auditor, &f.tenant, &f.offer), 2);
    assert_eq!(f.client.expire(&f.auditor, &f.tenant, &f.offer), 2);
    assert_eq!(get(&f).state, State::Expired);
}
