use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn h(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

#[test]
fn full_lifecycle() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &id);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    let r = c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    assert_eq!(r.status, ErasureStatus::Requested);
    let p = c.mark_in_progress(&op, &subject, &h(&env, 1), &1);
    assert_eq!(p.status, ErasureStatus::InProgress);
    let a = c.attest(&op, &subject, &h(&env, 1), &h(&env, 0xB0), &2);
    assert_eq!(a.status, ErasureStatus::InProgress);
    let d = c.complete(&op, &subject, &h(&env, 1), &3);
    assert_eq!(d.status, ErasureStatus::Completed);
    assert_eq!(c.audit_count(&subject), 4);
    assert_eq!(c.open_erasures(&subject), 0);
}

#[test]
fn retain_and_cancel() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(CareerErasure, ());
    let c = CareerErasureClient::new(&env, &id);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    c.request_erasure(&subject, &h(&env, 1), &h(&env, 0xA0), &0, &(NOW + DAY));
    let r = c.retain(&op, &subject, &h(&env, 1), &h(&env, 0xC0), &1);
    assert_eq!(r.status, ErasureStatus::PartiallyRetained);
    c.request_erasure(&subject, &h(&env, 2), &h(&env, 0xA0), &1, &(NOW + DAY));
    let r2 = c.cancel(&subject, &h(&env, 2));
    assert_eq!(r2.status, ErasureStatus::Cancelled);
}
