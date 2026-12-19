use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

const NOW: u64 = 1_800_000_000;

fn setup<'a>() -> (Env, CareerCandidateDashboardClient<'a>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(CareerCandidateDashboard, ());
    let client = CareerCandidateDashboardClient::new(&env, &id);
    let candidate = Address::generate(&env);
    (env, client, candidate)
}
fn h(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

#[test]
fn publish_and_verify_commitment() {
    let (env, c, cand) = setup();
    let s = c.publish_section(&cand, &Section::Applications, &h(&env, 1), &4, &0);
    assert_eq!(s.version, 1);
    assert_eq!(s.item_count, 4);
    assert!(c.verify_section(&cand, &Section::Applications, &h(&env, 1)));
    assert!(!c.verify_section(&cand, &Section::Applications, &h(&env, 2)));
    assert!(!c.verify_section(&cand, &Section::Offers, &h(&env, 1)));
    let s2 = c.publish_section(&cand, &Section::Applications, &h(&env, 2), &5, &1);
    assert_eq!(s2.version, 2);
    assert!(!c.verify_section(&cand, &Section::Applications, &h(&env, 1)));
}

#[test]
fn publish_is_idempotent_and_version_checked() {
    let (env, c, cand) = setup();
    let a = c.publish_section(&cand, &Section::Interviews, &h(&env, 1), &2, &0);
    let b = c.publish_section(&cand, &Section::Interviews, &h(&env, 1), &2, &0);
    assert_eq!(a, b);
    assert_eq!(c.get_section(&cand, &Section::Interviews).unwrap().version, 1);
    // stale version with different content is a conflict
    let err = c.try_publish_section(&cand, &Section::Interviews, &h(&env, 9), &2, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::VersionConflict);
    // future version is a conflict
    let err = c.try_publish_section(&cand, &Section::Interviews, &h(&env, 9), &2, &7).unwrap_err().unwrap();
    assert_eq!(err, Error::VersionConflict);
}

#[test]
fn rejects_empty_commitment_and_huge_counts() {
    let (env, c, cand) = setup();
    let zero = BytesN::from_array(&env, &[0u8; 32]);
    assert_eq!(c.try_publish_section(&cand, &Section::Tasks, &zero, &1, &0).unwrap_err().unwrap(), Error::InvalidInput);
    assert_eq!(c.try_publish_section(&cand, &Section::Tasks, &h(&env, 1), &(MAX_ITEM_COUNT + 1), &0).unwrap_err().unwrap(), Error::InvalidInput);
}

#[test]
fn sections_are_isolated_per_candidate() {
    let (env, c, cand) = setup();
    let other = Address::generate(&env);
    c.publish_section(&cand, &Section::Offers, &h(&env, 1), &1, &0);
    assert!(c.get_section(&other, &Section::Offers).is_none());
    // another candidate starts at version 0 independently
    let s = c.publish_section(&other, &Section::Offers, &h(&env, 5), &3, &0);
    assert_eq!(s.version, 1);
    assert!(!c.verify_section(&other, &Section::Offers, &h(&env, 1)));
}

#[test]
fn view_grants_are_scoped_time_boxed_and_revocable() {
    let (env, c, cand) = setup();
    let mentor = Address::generate(&env);
    assert!(!c.can_view(&cand, &mentor, &Section::Credentials));
    assert!(c.can_view(&cand, &cand, &Section::Credentials));
    c.grant_view(&cand, &mentor, &Section::Credentials, &(NOW + 1_000));
    assert!(c.can_view(&cand, &mentor, &Section::Credentials));
    // other sections stay private
    assert!(!c.can_view(&cand, &mentor, &Section::Offers));
    // expiry
    env.ledger().set_timestamp(NOW + 1_000);
    assert!(!c.can_view(&cand, &mentor, &Section::Credentials));
    // revoke
    env.ledger().set_timestamp(NOW);
    c.grant_view(&cand, &mentor, &Section::Offers, &(NOW + 1_000));
    c.revoke_view(&cand, &mentor, &Section::Offers);
    assert!(!c.can_view(&cand, &mentor, &Section::Offers));
}

#[test]
fn grant_bounds() {
    let (env, c, cand) = setup();
    let v = Address::generate(&env);
    assert_eq!(c.try_grant_view(&cand, &v, &Section::Tasks, &NOW).unwrap_err().unwrap(), Error::InvalidInput);
    assert_eq!(c.try_grant_view(&cand, &v, &Section::Tasks, &(NOW + MAX_GRANT_SECONDS + 1)).unwrap_err().unwrap(), Error::InvalidInput);
    assert_eq!(c.try_grant_view(&cand, &cand, &Section::Tasks, &(NOW + 10)).unwrap_err().unwrap(), Error::InvalidInput);
    c.grant_view(&cand, &v, &Section::Tasks, &(NOW + MAX_GRANT_SECONDS));
}

#[test]
fn candidate_authorization_is_required() {
    let env = Env::default(); // no mock_all_auths
    let id = env.register(CareerCandidateDashboard, ());
    let c = CareerCandidateDashboardClient::new(&env, &id);
    let cand = Address::generate(&env);
    assert!(c.try_publish_section(&cand, &Section::Tasks, &BytesN::from_array(&env, &[1u8; 32]), &1, &0).is_err());
}
