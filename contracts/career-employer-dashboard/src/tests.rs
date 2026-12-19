use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

struct F<'a> {
    env: Env,
    c: CareerEmployerDashboardClient<'a>,
    admin: Address,
    tenant: BytesN<32>,
    tadmin: Address,
    recruiter: Address,
    auditor: Address,
    viewer: Address,
}

fn h(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

fn setup<'a>() -> F<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_800_000_000);
    let id = env.register(CareerEmployerDashboard, ());
    let c = CareerEmployerDashboardClient::new(&env, &id);
    let admin = Address::generate(&env);
    let tadmin = Address::generate(&env);
    let (recruiter, auditor, viewer) = (Address::generate(&env), Address::generate(&env), Address::generate(&env));
    let tenant = h(&env, 1);
    c.initialize(&admin);
    c.set_tenant_admin(&admin, &tenant, &tadmin, &true);
    c.set_member(&tadmin, &tenant, &recruiter, &Some(Role::Recruiter));
    c.set_member(&tadmin, &tenant, &auditor, &Some(Role::Auditor));
    c.set_member(&tadmin, &tenant, &viewer, &Some(Role::Viewer));
    F { env, c, admin, tenant, tadmin, recruiter, auditor, viewer }
}

fn publish(f: &F, view: u8, metrics: u8, version: u32) -> ViewRecord {
    f.c.publish_view(&f.recruiter, &f.tenant, &h(&f.env, view), &ViewKind::Pipeline, &h(&f.env, metrics), &12, &version)
}

#[test]
fn publish_review_open_flow() {
    let f = setup();
    let v = publish(&f, 10, 0xA1, 0);
    assert_eq!(v.fairness, Fairness::Pending);
    assert_eq!(v.version, 1);
    // viewers cannot see an unreviewed view
    let err = f.c.try_open_view(&f.viewer, &f.tenant, &h(&f.env, 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::FairnessPending);
    let reviewed = f.c.review_fairness(&f.auditor, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF1), &1);
    assert_eq!(reviewed.fairness, Fairness::Cleared);
    assert_eq!(reviewed.reviewer, Some(f.auditor.clone()));
    let opened = f.c.open_view(&f.viewer, &f.tenant, &h(&f.env, 10));
    assert_eq!(opened.metrics_hash, h(&f.env, 0xA1));
    assert!(f.c.verify_view(&f.tenant, &h(&f.env, 10), &h(&f.env, 0xA1)));
    assert!(!f.c.verify_view(&f.tenant, &h(&f.env, 10), &h(&f.env, 0xA2)));
}

#[test]
fn audit_chain_records_publish_review_and_access() {
    let f = setup();
    assert_eq!(f.c.audit_count(&f.tenant), 0);
    publish(&f, 10, 0xA1, 0);
    let h1 = f.c.audit_head(&f.tenant);
    f.c.review_fairness(&f.auditor, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF1), &1);
    let h2 = f.c.audit_head(&f.tenant);
    f.c.open_view(&f.viewer, &f.tenant, &h(&f.env, 10));
    let h3 = f.c.audit_head(&f.tenant);
    assert_eq!(f.c.audit_count(&f.tenant), 3);
    assert!(h1 != h2 && h2 != h3 && h1 != BytesN::from_array(&f.env, &[0u8; 32]));
}

#[test]
fn republish_resets_fairness_and_is_idempotent() {
    let f = setup();
    let a = publish(&f, 10, 0xA1, 0);
    let b = publish(&f, 10, 0xA1, 0);
    assert_eq!(a, b);
    assert_eq!(f.c.audit_count(&f.tenant), 1);
    f.c.review_fairness(&f.auditor, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF1), &1);
    let v2 = publish(&f, 10, 0xA2, 1);
    assert_eq!(v2.version, 2);
    assert_eq!(v2.fairness, Fairness::Pending);
    assert!(!f.c.verify_view(&f.tenant, &h(&f.env, 10), &h(&f.env, 0xA2)));
    let err = f.c.try_publish_view(&f.recruiter, &f.tenant, &h(&f.env, 10), &ViewKind::Pipeline, &h(&f.env, 0xA3), &12, &1).unwrap_err().unwrap();
    assert_eq!(err, Error::VersionConflict);
}

#[test]
fn small_cohorts_and_empty_commitments_rejected() {
    let f = setup();
    let err = f.c.try_publish_view(&f.recruiter, &f.tenant, &h(&f.env, 10), &ViewKind::StageConversion, &h(&f.env, 1), &(MIN_COHORT - 1), &0).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    let zero = BytesN::from_array(&f.env, &[0u8; 32]);
    let err = f.c.try_publish_view(&f.recruiter, &f.tenant, &h(&f.env, 10), &ViewKind::TimeToHire, &zero, &MIN_COHORT, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
    f.c.publish_view(&f.recruiter, &f.tenant, &h(&f.env, 10), &ViewKind::OfferActivity, &h(&f.env, 1), &MIN_COHORT, &0);
}

#[test]
fn roles_are_enforced_deny_by_default() {
    let f = setup();
    let stranger = Address::generate(&f.env);
    // viewers and auditors cannot publish
    for who in [&f.viewer, &f.auditor, &stranger] {
        let err = f.c.try_publish_view(who, &f.tenant, &h(&f.env, 10), &ViewKind::Pipeline, &h(&f.env, 1), &10, &0).unwrap_err().unwrap();
        assert_eq!(err, Error::Unauthorized);
    }
    publish(&f, 10, 0xA1, 0);
    // recruiters and viewers cannot review
    for who in [&f.recruiter, &f.viewer, &stranger] {
        let err = f.c.try_review_fairness(who, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF1), &1).unwrap_err().unwrap();
        assert_eq!(err, Error::Unauthorized);
    }
    // non-members cannot open
    let err = f.c.try_open_view(&stranger, &f.tenant, &h(&f.env, 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    // only tenant admins manage members; platform admin alone cannot
    let err = f.c.try_set_member(&f.admin, &f.tenant, &stranger, &Some(Role::Viewer)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    let err = f.c.try_set_tenant_admin(&stranger, &f.tenant, &stranger, &true).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
}

#[test]
fn tenants_are_isolated() {
    let f = setup();
    publish(&f, 10, 0xA1, 0);
    let other_tenant = h(&f.env, 2);
    // roles in tenant 1 grant nothing in tenant 2
    assert_eq!(f.c.get_role(&other_tenant, &f.recruiter), None);
    let err = f.c.try_publish_view(&f.recruiter, &other_tenant, &h(&f.env, 10), &ViewKind::Pipeline, &h(&f.env, 1), &10, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    let err = f.c.try_open_view(&f.auditor, &other_tenant, &h(&f.env, 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    // a tenant-1 admin cannot assign members in tenant 2
    let err = f.c.try_set_member(&f.tadmin, &other_tenant, &f.recruiter, &Some(Role::Recruiter)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    // same view id in another tenant is a different record, and audit chains are separate
    let t2_admin = Address::generate(&f.env);
    let t2_recruiter = Address::generate(&f.env);
    f.c.set_tenant_admin(&f.admin, &other_tenant, &t2_admin, &true);
    f.c.set_member(&t2_admin, &other_tenant, &t2_recruiter, &Some(Role::Recruiter));
    f.c.publish_view(&t2_recruiter, &other_tenant, &h(&f.env, 10), &ViewKind::Pipeline, &h(&f.env, 0xB1), &20, &0);
    assert_eq!(f.c.audit_count(&f.tenant), 1);
    assert_eq!(f.c.audit_count(&other_tenant), 1);
    assert!(!f.c.verify_view(&other_tenant, &h(&f.env, 10), &h(&f.env, 0xA1)));
}

#[test]
fn fairness_review_separation_of_duty_and_states() {
    let f = setup();
    // an account holding both roles cannot clear its own view
    f.c.set_member(&f.tadmin, &f.tenant, &f.recruiter, &Some(Role::Auditor));
    f.c.set_member(&f.tadmin, &f.tenant, &f.auditor, &Some(Role::Recruiter));
    let v = f.c.publish_view(&f.auditor, &f.tenant, &h(&f.env, 10), &ViewKind::Pipeline, &h(&f.env, 1), &10, &0);
    f.c.set_member(&f.tadmin, &f.tenant, &f.auditor, &Some(Role::Auditor));
    let err = f.c.try_review_fairness(&f.auditor, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF1), &v.version).unwrap_err().unwrap();
    assert_eq!(err, Error::SeparationOfDuty);
    // a different auditor may flag it; flagged views stay hidden from viewers
    let flagged = f.c.review_fairness(&f.recruiter, &f.tenant, &h(&f.env, 10), &Fairness::Flagged, &h(&f.env, 0xF2), &v.version);
    assert_eq!(flagged.fairness, Fairness::Flagged);
    let err = f.c.try_open_view(&f.viewer, &f.tenant, &h(&f.env, 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::FairnessPending);
    // reviewed views cannot be re-reviewed with different outcomes
    let err = f.c.try_review_fairness(&f.recruiter, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF3), &v.version).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidState);
    // Pending is not a valid review outcome
    let err = f.c.try_review_fairness(&f.recruiter, &f.tenant, &h(&f.env, 10), &Fairness::Pending, &h(&f.env, 0xF3), &v.version).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidInput);
}

#[test]
fn removed_members_lose_access_immediately() {
    let f = setup();
    publish(&f, 10, 0xA1, 0);
    f.c.review_fairness(&f.auditor, &f.tenant, &h(&f.env, 10), &Fairness::Cleared, &h(&f.env, 0xF1), &1);
    f.c.open_view(&f.viewer, &f.tenant, &h(&f.env, 10));
    f.c.set_member(&f.tadmin, &f.tenant, &f.viewer, &None);
    let err = f.c.try_open_view(&f.viewer, &f.tenant, &h(&f.env, 10)).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    assert_eq!(f.c.get_role(&f.tenant, &f.viewer), None);
}

#[test]
fn unknown_view_and_double_initialize() {
    let f = setup();
    assert_eq!(f.c.try_open_view(&f.recruiter, &f.tenant, &h(&f.env, 77)).unwrap_err().unwrap(), Error::NotFound);
    assert_eq!(f.c.try_review_fairness(&f.auditor, &f.tenant, &h(&f.env, 77), &Fairness::Cleared, &h(&f.env, 1), &1).unwrap_err().unwrap(), Error::NotFound);
    assert_eq!(f.c.try_initialize(&f.admin).unwrap_err().unwrap(), Error::AlreadyInitialized);
}
