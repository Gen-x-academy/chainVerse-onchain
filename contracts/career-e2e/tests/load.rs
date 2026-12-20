//! CAREER-119 load tests: realistic bursts of Career lifecycle operations.
//!
//! These tests are deterministic. "Contention" is modelled by sending the same
//! request twice (client retry), by two callers that read the same version, and
//! by filling bounded storage. No wall-clock timing is asserted.

use career_candidate_dashboard::{Error as DashError, Section};
use career_credential_lifecycle::{Error as CredError, Presentation, State as CredState};
use career_engagement_scheduling::Error as SchedError;
use career_interview_rescheduling::{ContractError as ReschedError, State as ReschedState};
use career_offer_acceptance_intent::ContractError as AcceptanceError;
use career_offer_drafts::{ContractError as DraftError, State as DraftState};
use career_stipend_releases::{ContractError as ReleaseError, ReleaseState};
use career_workflow_coordinator::{ContractError as WorkflowError, WorkflowStatus};
use career_e2e::fixture::{World, START};
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::Vec;

#[test]
fn discovery_burst_publishes_one_section_per_candidate_and_keeps_grants_bounded() {
    let w = World::new();
    let mut viewers: Vec<soroban_sdk::Address> = Vec::new(&w.env);
    for i in 0..8u32 {
        let viewer = soroban_sdk::Address::generate(&w.env);
        viewers.push_back(viewer.clone());
        // Same candidate, same section, same starting version: one wins.
        let first = w.dashboard.publish_section(
            &w.candidate,
            &Section::Applications,
            &w.bytes(10 + i as u8),
            &3,
            &(i),
        );
        assert_eq!(first.version, i + 1);
        // A stale contender using the previous version is rejected.
        if i > 0 {
            assert_eq!(
                w.dashboard.try_publish_section(
                    &w.candidate,
                    &Section::Applications,
                    &w.bytes(99),
                    &4,
                    &(i - 1),
                ),
                Err(Ok(DashError::VersionConflict))
            );
        }
        let ok = w.dashboard.try_grant_view(
            &w.candidate,
            &viewer,
            &Section::Applications,
            &(START + 1_000),
        );
        assert!(ok.is_ok());
    }
    assert!(w
        .dashboard
        .can_view(&w.candidate, &viewers.get(0).unwrap(), &Section::Applications));
    // Past the grant window discovery fails closed.
    w.env.ledger().set_timestamp(START + 1_001);
    assert!(!w
        .dashboard
        .can_view(&w.candidate, &viewers.get(0).unwrap(), &Section::Applications));
    assert_eq!(
        w.dashboard.try_grant_view(
            &w.candidate,
            &w.stranger,
            &Section::Applications,
            &(START + 1_001),
        ),
        Err(Ok(DashError::InvalidInput))
    );
}

#[test]
fn application_burst_creates_one_workflow_per_application_and_conflicts_on_reuse() {
    let w = World::new();
    for i in 0..16u8 {
        let wf = w.bytes(50 + i);
        let subject = w.bytes(100 + i);
        w.workflow.create_workflow(&w.admin, &wf, &subject);
        // Retry with the same payload converges without a second event.
        w.workflow.create_workflow(&w.admin, &wf, &subject);
        assert_eq!(w.env.events().all().len(), 0);
        // Reusing the workflow id for a different subject is refused.
        assert_eq!(
            w.workflow
                .try_create_workflow(&w.admin, &wf, &w.bytes(200 + i)),
            Err(Ok(WorkflowError::Conflict))
        );
        let stored = w.workflow.get_workflow(&wf);
        assert_eq!(stored.status, WorkflowStatus::Pending);
        assert_eq!(stored.version, 1);
    }
}

#[test]
fn interview_burst_books_one_slot_and_survives_duplicate_callbacks() {
    let w = World::new();
    for i in 0..8u64 {
        let booking = w.bytes(10 + i as u8);
        let window = w.window(START + 100 + i * 100, START + 150 + i * 100);
        let candidate = soroban_sdk::Address::generate(&w.env);
        w.scheduling.book(&w.interviewer, &candidate, &booking, &window);
        // Retry booking with the same id is rejected, not duplicated.
        assert_eq!(
            w.scheduling
                .try_book(&w.interviewer, &candidate, &booking, &window),
            Err(Ok(SchedError::AlreadyExists))
        );
        w.scheduling.confirm_booking(&booking);
        // Duplicate confirmation from a retried client cannot reserve twice.
        assert_eq!(
            w.scheduling.try_confirm_booking(&booking),
            Err(Ok(SchedError::InvalidState))
        );
        // A competing booking for the same interviewer window loses once the
        // first booking is confirmed and the slot is busy.
        let other = soroban_sdk::Address::generate(&w.env);
        assert_eq!(
            w.scheduling.try_book(
                &w.interviewer,
                &other,
                &w.bytes(80 + i as u8),
                &window
            ),
            Err(Ok(SchedError::InvalidState))
        );
    }
}

#[test]
fn decision_burst_serializes_draft_signatures_and_reschedule_decisions() {
    let w = World::new();
    let offer = w.bytes(20);
    let mut input = w.draft_input(offer.clone(), START + 5_000);
    input.threshold = 2;
    w.drafts.create(&w.employer, &w.tenant, &input);
    w.drafts.add_signer(&w.employer, &w.tenant, &offer, &w.stranger);
    let v = w.drafts.add_signer(&w.employer, &w.tenant, &offer, &w.auditor);
    let v = w.drafts.submit(&w.employer, &w.tenant, &offer, &v);

    // Two signers read version v. The first commits; the second is stale.
    let v1 = w.drafts.sign(&w.stranger, &w.tenant, &offer, &v);
    assert_eq!(
        w.drafts.try_sign(&w.auditor, &w.tenant, &offer, &v),
        Err(Ok(DraftError::Stale))
    );
    // Retry with the fresh version converges and seals once.
    let v2 = w.drafts.sign(&w.auditor, &w.tenant, &offer, &v1);
    // Duplicate signature from the same signer is idempotent.
    let v3 = w.drafts.sign(&w.auditor, &w.tenant, &offer, &v1);
    assert_eq!(v2, v3);
    assert_eq!(w.drafts.get(&w.employer, &w.tenant, &offer).state, DraftState::Signed);

    // Reschedule decision: only one open proposal per interview, stale approval fails.
    let interview = w.bytes(60);
    let proposal = w.bytes(61);
    let pv = w.rescheduling.propose(
        &w.candidate,
        &w.tenant,
        &w.reschedule_input(interview.clone(), proposal.clone(), START + 60_000),
    );
    assert_eq!(
        w.rescheduling.propose(
            &w.candidate,
            &w.tenant,
            &w.reschedule_input(interview.clone(), proposal.clone(), START + 60_000),
        ),
        pv
    );
    assert_eq!(
        w.rescheduling.try_propose(
            &w.candidate,
            &w.tenant,
            &w.reschedule_input(interview.clone(), w.bytes(62), START + 60_000),
        ),
        Err(Ok(ReschedError::LimitReached))
    );
    let hash = w.bytes(63);
    let av = w.rescheduling.approve(
        &w.interviewer,
        &w.tenant,
        &interview,
        &proposal,
        &pv,
        &hash,
    );
    assert_eq!(av, 2);
    // Idempotent same-hash approval returns the stored version without a new event.
    assert_eq!(
        w.rescheduling.approve(&w.interviewer, &w.tenant, &interview, &proposal, &pv, &hash),
        av
    );
    assert_eq!(w.env.events().all().len(), 0);
    assert_eq!(
        w.rescheduling.get(&w.interviewer, &w.tenant, &interview, &proposal).state,
        ReschedState::Applied
    );
}

#[test]
fn offer_acceptance_burst_records_one_intent_per_offer_and_rejects_replay() {
    let w = World::new();
    for i in 0..10u8 {
        let offer = w.bytes(30 + i);
        let nonce = w.bytes(70 + i);
        let request_id = w.bytes(110 + i);
        let request_hash = w.bytes(150 + i);
        let expires = START + 500 + i as u64;
        w.acceptance.record_acceptance(
            &w.candidate,
            &w.tenant,
            &offer,
            &w.bytes(180 + i),
            &1,
            &nonce,
            &expires,
            &request_id,
            &request_hash,
        );
        // Identical retry is idempotent and emits no second event.
        w.acceptance.record_acceptance(
            &w.candidate,
            &w.tenant,
            &offer,
            &w.bytes(180 + i),
            &1,
            &nonce,
            &expires,
            &request_id,
            &request_hash,
        );
        assert_eq!(w.env.events().all().len(), 0);

        // Same offer, other candidate/request loses.
        assert!(matches!(
            w.acceptance.try_record_acceptance(
                &w.candidate_b,
                &w.tenant,
                &offer,
                &w.bytes(180 + i),
                &1,
                &w.bytes(200 + i),
                &expires,
                &w.bytes(220 + i),
                &w.bytes(240 + i),
            ),
            Err(Ok(AcceptanceError::Unauthorized))
        ));
        // Nonce reuse on the same offer under a new request id is rejected.
        assert_eq!(
            w.acceptance.try_record_acceptance(
                &w.candidate,
                &w.tenant,
                &offer,
                &w.bytes(180 + i),
                &1,
                &nonce,
                &expires,
                &w.bytes(140 + i),
                &w.bytes(141 + i),
            ),
            Err(Ok(AcceptanceError::NonceUsed))
        );
    }
}

#[test]
fn credential_burst_confirms_once_and_presentation_reads_are_scoped() {
    let w = World::new();
    for i in 0..8u8 {
        let cred_id = w.bytes(10 + i);
        w.credentials.propose_completion(
            &w.employer,
            &cred_id,
            &w.supervisor,
            &w.candidate,
            &w.bytes(60 + i),
        );
        // Concurrent duplicate proposal cannot overwrite the record.
        assert_eq!(
            w.credentials.try_propose_completion(
                &w.employer,
                &cred_id,
                &w.supervisor,
                &w.candidate,
                &w.bytes(90 + i),
            ),
            Err(Ok(CredError::AlreadyExists))
        );
        w.credentials.confirm_completion(&cred_id);
        // Duplicate confirm is refused; state stays Attested at version 2.
        assert_eq!(
            w.credentials.try_confirm_completion(&cred_id),
            Err(Ok(CredError::InvalidState))
        );

        let presentation_id = w.bytes(120 + i);
        let mut claims = Vec::new(&w.env);
        claims.push_back(w.bytes(150 + i));
        w.credentials.create_presentation(
            &presentation_id,
            &Presentation {
                credential_id: cred_id.clone(),
                audience: w.stranger.clone(),
                claim_hashes: claims.clone(),
                terms_hash: w.bytes(151 + i),
                expires_at: START + 10_000,
                withdrawn: false,
            },
        );
        // Duplicate presentation id is rejected.
        assert_eq!(
            w.credentials.try_create_presentation(
                &presentation_id,
                &Presentation {
                    credential_id: cred_id,
                    audience: w.stranger.clone(),
                    claim_hashes: claims,
                    terms_hash: w.bytes(151 + i),
                    expires_at: START + 10_000,
                    withdrawn: false,
                },
            ),
            Err(Ok(CredError::AlreadyExists))
        );
        assert_eq!(w.credentials.view_presentation(&presentation_id).len(), 1);
    }
    // Past expiry, view fails closed.
    w.env.ledger().set_timestamp(START + 10_000);
    assert_eq!(
        w.credentials.try_view_presentation(&w.bytes(120)),
        Err(Ok(CredError::Expired))
    );
}

#[test]
fn settlement_burst_releases_each_installment_once_and_preserves_versions() {
    let w = World::new();
    for i in 0..8u8 {
        let release_id = w.bytes(10 + i);
        let condition = w.bytes(42);
        let release_at = START + 100;
        let challenge_end = START + 200;
        let request = w.schedule_request(release_id.clone(), 1_000, release_at, challenge_end);
        let scheduled = w
            .releases
            .schedule_release(&w.finance, &w.tenant, &w.bytes(70 + i), &request);
        assert_eq!(scheduled.state, ReleaseState::Scheduled);
        assert_eq!(scheduled.version, 1);
        // Same request id retry is idempotent.
        let retry = w
            .releases
            .schedule_release(&w.finance, &w.tenant, &w.bytes(70 + i), &request);
        assert_eq!(retry.version, 1);
        // Conflicting payload under the same request id is rejected.
        let mut conflict = request.clone();
        conflict.amount = 2_000;
        assert_eq!(
            w.releases
                .try_schedule_release(&w.finance, &w.tenant, &w.bytes(70 + i), &conflict),
            Err(Ok(ReleaseError::RequestConflict))
        );

        w.env.ledger().set_timestamp(START + 250);
        let rel_request = w.bytes(100 + i);
        let reason = w.bytes(130 + i);
        let released = w.releases.release_installment(
            &w.finance,
            &w.tenant,
            &release_id,
            &rel_request,
            &condition,
            &true,
            &reason,
            &1,
        );
        assert_eq!(released.state, ReleaseState::Released);
        assert_eq!(released.version, 2);
        // Retry of the same release request is idempotent and emits no event.
        let again = w.releases.release_installment(
            &w.finance,
            &w.tenant,
            &release_id,
            &rel_request,
            &condition,
            &true,
            &reason,
            &1,
        );
        assert_eq!(again.version, 2);
        assert_eq!(w.env.events().all().len(), 0);
        // A second release attempt with a different request id is a stale state.
        assert_eq!(
            w.releases.try_release_installment(
                &w.finance,
                &w.tenant,
                &release_id,
                &w.bytes(140 + i),
                &condition,
                &true,
                &reason,
                &2,
            ),
            Err(Ok(ReleaseError::InvalidState))
        );
    }
}

#[test]
fn full_career_lifecycle_burst_keeps_versions_monotonic() {
    let w = World::new();
    let wf = w.bytes(1);
    let subject = w.bytes(2);
    w.workflow.create_workflow(&w.admin, &wf, &subject);
    let offer = w.bytes(3);
    w.drafts.create(&w.employer, &w.tenant, &w.draft_input(offer.clone(), START + 5_000));
    w.drafts.add_signer(&w.employer, &w.tenant, &offer, &w.stranger);
    let v = w.drafts.get(&w.employer, &w.tenant, &offer).version;
    let v = w.drafts.submit(&w.employer, &w.tenant, &offer, &v);
    w.drafts.sign(&w.stranger, &w.tenant, &offer, &v);

    let cred = w.bytes(4);
    w.credentials.propose_completion(
        &w.employer,
        &cred,
        &w.supervisor,
        &w.candidate,
        &w.bytes(5),
    );
    w.credentials.confirm_completion(&cred);
    assert_eq!(w.credentials.credential(&cred).state, CredState::Attested);

    w.acceptance.record_acceptance(
        &w.candidate,
        &w.tenant,
        &offer,
        &w.bytes(6),
        &1,
        &w.bytes(7),
        &(START + 2_000),
        &w.bytes(8),
        &w.bytes(9),
    );
    w.workflow.advance(
        &w.admin,
        &wf,
        &career_workflow_coordinator::WorkflowStep::Init,
        &career_workflow_coordinator::WorkflowStep::Offer,
    );
    w.workflow.advance(
        &w.admin,
        &wf,
        &career_workflow_coordinator::WorkflowStep::Offer,
        &career_workflow_coordinator::WorkflowStep::Stipend,
    );
    let release_id = w.bytes(10);
    let req = w.schedule_request(release_id.clone(), 500, START + 10, START + 20);
    w.releases
        .schedule_release(&w.finance, &w.tenant, &w.bytes(11), &req);
    w.env.ledger().set_timestamp(START + 30);
    w.releases.release_installment(
        &w.finance,
        &w.tenant,
        &release_id,
        &w.bytes(12),
        &w.bytes(42),
        &true,
        &w.bytes(13),
        &1,
    );
    w.workflow.complete(&w.admin, &wf);
    let done = w.workflow.get_workflow(&wf);
    assert_eq!(done.status, WorkflowStatus::Completed);
    assert!(w.workflow.is_complete(&wf));
    // Version grew once per transition; retries do not inflate it.
    assert_eq!(done.version, 4);
    w.workflow.complete(&w.admin, &wf);
    assert_eq!(w.workflow.get_workflow(&wf).version, 4);
}
