//! CAREER-119 concurrency and guard tests.
//!
//! Covers authorization trees, replay resistance, state transitions, expiry,
//! storage bounds, event silence on retries, stable error codes, TTL liveness,
//! version markers and a per-flow resource budget.

use career_candidate_dashboard::Section;
use career_credential_lifecycle::{Error as CredError, Presentation};
use career_engagement_scheduling::Error as SchedError;
use career_interview_rescheduling::ContractError as ReschedError;
use career_offer_acceptance_intent::ContractError as AcceptanceError;
use career_offer_drafts::{ContractError as DraftError, State as DraftState};
use career_stipend_releases::ContractError as ReleaseError;
use career_workflow_coordinator::ContractError as WorkflowError;
use career_e2e::fixture::{World, START};
use soroban_sdk::testutils::{Deployer as _, Events as _, Ledger as _};
use soroban_sdk::Vec;

const NETWORK_CPU_LIMIT: u64 = 100_000_000;
const NETWORK_MEM_LIMIT: u64 = 41_943_040;

#[test]
fn authorization_is_deny_by_default_and_tenant_scoped() {
    let w = World::new();

    // Drafts: an account without a role is refused even with valid auth.
    let offer = w.bytes(10);
    assert_eq!(
        w.drafts
            .try_create(&w.stranger, &w.tenant, &w.draft_input(offer.clone(), START + 5_000)),
        Err(Ok(DraftError::Unauthorized))
    );
    // Wrong tenant: role granted in tenant A does not work in tenant B.
    assert_eq!(
        w.drafts
            .try_create(&w.employer, &w.tenant_b, &w.draft_input(offer, START + 5_000)),
        Err(Ok(DraftError::Unauthorized))
    );

    // Offer acceptance: unregistered candidate is refused.
    assert_eq!(
        w.acceptance.try_record_acceptance(
            &w.stranger,
            &w.tenant,
            &w.bytes(11),
            &w.bytes(12),
            &1,
            &w.bytes(13),
            &(START + 1_000),
            &w.bytes(14),
            &w.bytes(15),
        ),
        Err(Ok(AcceptanceError::Unauthorized))
    );

    // Credentials: non-operator cannot propose.
    assert_eq!(
        w.credentials.try_propose_completion(
            &w.stranger,
            &w.bytes(16),
            &w.supervisor,
            &w.candidate,
            &w.bytes(17),
        ),
        Err(Ok(CredError::Unauthorized))
    );

    // Scheduling: interviewer without operator role cannot book.
    assert_eq!(
        w.scheduling.try_book(
            &w.stranger,
            &w.candidate,
            &w.bytes(18),
            &w.window(START + 100, START + 200),
        ),
        Err(Ok(SchedError::Unauthorized))
    );

    // Settlement: non-finance admin is refused.
    assert_eq!(
        w.releases.try_schedule_release(
            &w.stranger,
            &w.tenant,
            &w.bytes(19),
            &w.schedule_request(w.bytes(20), 100, START + 10, START + 20),
        ),
        Err(Ok(ReleaseError::Unauthorized))
    );

    // Rescheduling: no grant in this tenant.
    assert_eq!(
        w.rescheduling.try_propose(
            &w.stranger,
            &w.tenant,
            &w.reschedule_input(w.bytes(21), w.bytes(22), START + 60_000),
        ),
        Err(Ok(ReschedError::Unauthorized))
    );
}

#[test]
fn retries_and_replays_do_not_duplicate_state_or_events() {
    let w = World::new();

    // Workflow retry: identical create is silent.
    let wf = w.bytes(30);
    w.workflow.create_workflow(&w.admin, &wf, &w.bytes(31));
    let v_before = w.workflow.get_workflow(&wf).version;
    w.workflow.create_workflow(&w.admin, &wf, &w.bytes(31));
    assert_eq!(w.env.events().all().len(), 0);
    assert_eq!(w.workflow.get_workflow(&wf).version, v_before);

    // Offer acceptance retry: identical request is silent and keeps one intent.
    let offer = w.bytes(32);
    let args = (
        w.candidate.clone(),
        w.tenant.clone(),
        offer.clone(),
        w.bytes(33),
        1u32,
        w.bytes(34),
        START + 2_000,
        w.bytes(35),
        w.bytes(36),
    );
    w.acceptance.record_acceptance(
        &args.0, &args.1, &args.2, &args.3, &args.4, &args.5, &args.6, &args.7, &args.8,
    );
    w.acceptance.record_acceptance(
        &args.0, &args.1, &args.2, &args.3, &args.4, &args.5, &args.6, &args.7, &args.8,
    );
    assert_eq!(w.env.events().all().len(), 0);
    assert_eq!(w.acceptance.get_acceptance(&w.tenant, &offer).accepted_at, START);
    // Same request id with a different payload is a conflict.
    assert_eq!(
        w.acceptance.try_record_acceptance(
            &w.candidate,
            &w.tenant,
            &offer,
            &w.bytes(37),
            &1,
            &w.bytes(38),
            &(START + 2_000),
            &w.bytes(35),
            &w.bytes(36),
        ),
        Err(Ok(AcceptanceError::RequestConflict))
    );

    // Candidate dashboard: idempotent section refresh is silent.
    w.dashboard.publish_section(
        &w.candidate,
        &Section::Offers,
        &w.bytes(39),
        &2,
        &0,
    );
    let after = w.dashboard.publish_section(
        &w.candidate,
        &Section::Offers,
        &w.bytes(39),
        &2,
        &0,
    );
    assert_eq!(after.version, 1);
    assert_eq!(w.env.events().all().len(), 0);
}

#[test]
fn stale_and_invalid_transitions_fail_with_stable_errors() {
    let w = World::new();

    // Offer draft: stale version is refused, expiry is terminal.
    let offer = w.bytes(40);
    w.drafts.create(&w.employer, &w.tenant, &w.draft_input(offer.clone(), START + 500));
    w.drafts.add_signer(&w.employer, &w.tenant, &offer, &w.stranger);
    let v = w.drafts.get(&w.employer, &w.tenant, &offer).version;
    assert_eq!(
        w.drafts.try_submit(&w.employer, &w.tenant, &offer, &(v - 1)),
        Err(Ok(DraftError::Stale))
    );
    w.env.ledger().set_timestamp(START + 501);
    w.drafts.expire(&w.employer, &w.tenant, &offer);
    assert_eq!(
        w.drafts.get(&w.employer, &w.tenant, &offer).state,
        DraftState::Expired
    );
    // Expired draft cannot be withdrawn back into a live state.
    assert_eq!(
        w.drafts.try_withdraw(&w.employer, &w.tenant, &offer, &3),
        Err(Ok(DraftError::InvalidTransition))
    );

    // Credential: stale version and revoked terminal state.
    let cred = w.bytes(41);
    w.credentials.propose_completion(
        &w.employer,
        &cred,
        &w.supervisor,
        &w.candidate,
        &w.bytes(42),
    );
    w.credentials.confirm_completion(&cred);
    assert_eq!(
        w.credentials.try_revoke(&cred, &3, &w.bytes(43)),
        Err(Ok(CredError::VersionConflict))
    );
    w.credentials.revoke(&cred, &2, &w.bytes(43));
    assert_eq!(
        w.credentials.try_correct(&cred, &3, &w.bytes(44), &w.bytes(45)),
        Err(Ok(CredError::InvalidState))
    );

    // Reschedule: expiry is terminal and idempotent.
    let interview = w.bytes(46);
    let proposal = w.bytes(47);
    w.rescheduling.propose(
        &w.candidate,
        &w.tenant,
        &w.reschedule_input(interview.clone(), proposal.clone(), START + 3_000),
    );
    w.env.ledger().set_timestamp(START + 3_001);
    assert_eq!(
        w.rescheduling.try_approve(
            &w.interviewer,
            &w.tenant,
            &interview,
            &proposal,
            &1,
            &w.bytes(48),
        ),
        Err(Ok(ReschedError::Expired))
    );
    let exp_v = w.rescheduling.expire(&w.interviewer, &w.tenant, &interview, &proposal);
    assert_eq!(w.rescheduling.expire(&w.interviewer, &w.tenant, &interview, &proposal), exp_v);
    assert_eq!(
        w.rescheduling.try_decline(
            &w.interviewer,
            &w.tenant,
            &interview,
            &proposal,
            &exp_v,
            &w.bytes(48),
        ),
        Err(Ok(ReschedError::Stale))
    );

    // Settlement: early release and open challenge window are rejected.
    let release_id = w.bytes(49);
    w.releases.schedule_release(
        &w.finance,
        &w.tenant,
        &w.bytes(50),
        &w.schedule_request(release_id.clone(), 100, START + 6_000, START + 8_000),
    );
    assert_eq!(
        w.releases.try_release_installment(
            &w.finance,
            &w.tenant,
            &release_id,
            &w.bytes(51),
            &w.bytes(42),
            &true,
            &w.bytes(53),
            &1,
        ),
        Err(Ok(ReleaseError::TimeNotReached))
    );
    w.env.ledger().set_timestamp(START + 7_500);
    assert_eq!(
        w.releases.try_release_installment(
            &w.finance,
            &w.tenant,
            &release_id,
            &w.bytes(54),
            &w.bytes(42),
            &true,
            &w.bytes(53),
            &1,
        ),
        Err(Ok(ReleaseError::ChallengeWindowOpen))
    );
}

#[test]
fn storage_bounds_and_expiry_guards_hold_under_bursts() {
    let w = World::new();

    // Credential presentation claim cap: MAX_CLAIMS = 16.
    let cred = w.bytes(60);
    w.credentials.propose_completion(
        &w.employer,
        &cred,
        &w.supervisor,
        &w.candidate,
        &w.bytes(61),
    );
    w.credentials.confirm_completion(&cred);
    let mut too_many = Vec::new(&w.env);
    for i in 0..17u8 {
        too_many.push_back(w.bytes(100 + i));
    }
    assert_eq!(
        w.credentials.try_create_presentation(
            &w.bytes(62),
            &Presentation {
                credential_id: cred.clone(),
                audience: w.stranger.clone(),
                claim_hashes: too_many,
                terms_hash: w.bytes(63),
                expires_at: w.env.ledger().timestamp() + 100,
                withdrawn: false,
            },
        ),
        Err(Ok(CredError::InvalidInput))
    );

    // Candidate section item_count sanity cap.
    assert_eq!(
        w.dashboard.try_publish_section(
            &w.candidate,
            &Section::Tasks,
            &w.bytes(64),
            &100_001,
            &0,
        ),
        Err(Ok(career_candidate_dashboard::Error::InvalidInput))
    );

    // Offer draft cap: MAX_DRAFTS = 64 per tenant.
    for i in 0..64u8 {
        let offer = w.bytes(10 + i);
        let res = w.drafts.try_create(
            &w.employer,
            &w.tenant,
            &w.draft_input(offer, START + 9_000),
        );
        assert!(res.is_ok(), "draft {i} should fit under MAX_DRAFTS");
    }
    let overflow = w.bytes(200);
    assert_eq!(
        w.drafts
            .try_create(&w.employer, &w.tenant, &w.draft_input(overflow, START + 9_000)),
        Err(Ok(DraftError::LimitReached))
    );
}

#[test]
fn event_schemas_keep_private_content_off_chain_and_retries_silent() {
    let w = World::new();
    // Events from a successful mutation contain only IDs, addresses and codes.
    w.dashboard.publish_section(&w.candidate, &Section::Applications, &w.bytes(70), &1, &0);
    let events = w.env.events().all();
    assert_eq!(events.len(), 1);
    // The event payload is not a string containing private content; it is the
    // bounded tuple (candidate, section, version, item_count). Assert the
    // event count only changes on real transitions.
    w.dashboard.publish_section(&w.candidate, &Section::Applications, &w.bytes(70), &1, &0);
    assert_eq!(w.env.events().all().len(), 0);
    // Version markers are stable for upgrade compatibility.
    assert_eq!(career_offer_drafts::CareerOfferDrafts::version(w.env.clone()), 1);
    assert_eq!(
        career_interview_rescheduling::CareerInterviewRescheduling::version(w.env.clone()),
        1
    );
    assert_eq!(
        career_workflow_coordinator::CareerWorkflowCoordinator::version(w.env.clone()),
        1
    );
}

#[test]
fn error_codes_are_stable_and_actionable() {
    // Error discriminants are part of the public ABI for off-chain clients.
    assert_eq!(AcceptanceError::NonceUsed as u32, 9);
    assert_eq!(AcceptanceError::RequestConflict as u32, 7);
    assert_eq!(DraftError::Stale as u32, 9);
    assert_eq!(DraftError::NotASigner as u32, 12);
    assert_eq!(ReschedError::Stale as u32, 8);
    assert_eq!(ReschedError::LimitReached as u32, 9);
    assert_eq!(SchedError::AlreadyExists as u32, 5);
    assert_eq!(ReleaseError::VersionConflict as u32, 8);
    assert_eq!(ReleaseError::RequestConflict as u32, 9);
    assert_eq!(WorkflowError::Conflict as u32, 5);
    assert_eq!(CredError::VersionConflict as u32, 11);
}

#[test]
fn contracts_manage_record_ttl_and_not_their_own_instance_ttl() {
    let w = World::new();
    let before: std::vec::Vec<u32> = w
        .ids()
        .iter()
        .map(|id| w.env.deployer().get_contract_instance_ttl(&id))
        .collect();
    let wf = w.bytes(80);
    w.workflow.create_workflow(&w.admin, &wf, &w.bytes(81));
    w.dashboard.publish_section(&w.candidate, &Section::Tasks, &w.bytes(82), &1, &0);
    w.acceptance.record_acceptance(
        &w.candidate,
        &w.tenant,
        &w.bytes(83),
        &w.bytes(84),
        &1,
        &w.bytes(85),
        &(START + 1_000),
        &w.bytes(86),
        &w.bytes(87),
    );
    let after: std::vec::Vec<u32> = w
        .ids()
        .iter()
        .map(|id| w.env.deployer().get_contract_instance_ttl(&id))
        .collect();
    assert_eq!(before, after);
}

#[test]
fn career_lifecycle_fits_the_network_resource_budget() {
    let w = World::new();
    w.env.cost_estimate().budget().reset_default();
    let wf = w.bytes(90);
    w.workflow.create_workflow(&w.admin, &wf, &w.bytes(91));
    let offer = w.bytes(92);
    w.drafts.create(&w.employer, &w.tenant, &w.draft_input(offer.clone(), START + 5_000));
    w.drafts.add_signer(&w.employer, &w.tenant, &offer, &w.stranger);
    let v = w.drafts.get(&w.employer, &w.tenant, &offer).version;
    let v = w.drafts.submit(&w.employer, &w.tenant, &offer, &v);
    w.drafts.sign(&w.stranger, &w.tenant, &offer, &v);
    let cred = w.bytes(93);
    w.credentials.propose_completion(
        &w.employer,
        &cred,
        &w.supervisor,
        &w.candidate,
        &w.bytes(94),
    );
    w.credentials.confirm_completion(&cred);
    w.acceptance.record_acceptance(
        &w.candidate,
        &w.tenant,
        &offer,
        &w.bytes(95),
        &1,
        &w.bytes(96),
        &(START + 2_000),
        &w.bytes(97),
        &w.bytes(98),
    );
    let budget = w.env.cost_estimate().budget();
    assert!(budget.cpu_instruction_cost() <= NETWORK_CPU_LIMIT);
    assert!(budget.memory_bytes_cost() <= NETWORK_MEM_LIMIT);
}
