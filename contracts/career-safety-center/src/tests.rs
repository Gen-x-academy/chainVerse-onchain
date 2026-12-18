use super::*;
use soroban_sdk::{testutils::Address as _, BytesN, Env};

fn setup(env: &Env) -> (CareerSafetyCenterClient<'_>, Address, Address) {
    env.mock_all_auths();
    let id = env.register(CareerSafetyCenter, ());
    let client = CareerSafetyCenterClient::new(env, &id);
    let admin = Address::generate(env);
    let op = Address::generate(env);
    client.initialize(&admin);
    client.set_operator(&admin, &op, &true);
    (client, op, admin)
}
fn b32(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

#[test]
fn submit_and_progress_case() {
    let env = Env::default();
    let (client, op, _) = setup(&env);
    let reporter = Address::generate(&env);
    let (tenant, case_id) = (b32(&env, 1), b32(&env, 2));
    let case = client.submit_case(&reporter, &tenant, &case_id, &CaseCategory::Scam, &b32(&env, 3), &b32(&env, 4));
    assert_eq!(case.status, CaseStatus::Open);
    let reviewed = client.update_case(&op, &tenant, &case_id, &CaseStatus::UnderReview, &b32(&env, 5), &1);
    assert_eq!(reviewed.status, CaseStatus::UnderReview);
    let resolved = client.update_case(&op, &tenant, &case_id, &CaseStatus::Resolved, &b32(&env, 6), &2);
    assert_eq!(resolved.status, CaseStatus::Resolved);
}

#[test]
fn deny_by_default_and_invalid_transition() {
    let env = Env::default();
    let (client, _op, _) = setup(&env);
    let reporter = Address::generate(&env);
    let stranger = Address::generate(&env);
    let (tenant, case_id) = (b32(&env, 1), b32(&env, 2));
    client.submit_case(&reporter, &tenant, &case_id, &CaseCategory::Emergency, &b32(&env, 3), &b32(&env, 4));

    let err = client.try_update_case(&stranger, &tenant, &case_id, &CaseStatus::UnderReview, &b32(&env, 5), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);

    let err = client.try_update_case(&_op, &tenant, &case_id, &CaseStatus::Resolved, &b32(&env, 5), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidState);
}

#[test]
fn duplicate_report_idempotent_and_block_choice() {
    let env = Env::default();
    let (client, _, _) = setup(&env);
    let reporter = Address::generate(&env);
    let (tenant, case_id) = (b32(&env, 1), b32(&env, 2));
    let a = client.submit_case(&reporter, &tenant, &case_id, &CaseCategory::Privacy, &b32(&env, 3), &b32(&env, 4));
    let b = client.submit_case(&reporter, &tenant, &case_id, &CaseCategory::Privacy, &b32(&env, 3), &b32(&env, 4));
    assert_eq!(a, b);

    let subject = b32(&env, 9);
    assert!(!client.is_blocked(&reporter, &tenant, &subject));
    client.set_block(&reporter, &tenant, &subject, &true);
    assert!(client.is_blocked(&reporter, &tenant, &subject));
    client.set_block(&reporter, &tenant, &subject, &false);
    assert!(!client.is_blocked(&reporter, &tenant, &subject));
}
