//! Cross-contract test harness for CAREER-119.
//!
//! The Career Launchpad contracts are independently deployable and do not call
//! each other. This crate puts them on one simulated ledger so load and
//! contention tests can drive the same lifecycle an off-chain orchestrator
//! drives.
//!
//! Soroban executes one contract call at a time inside a transaction. A
//! "concurrent" request in these tests is therefore a second caller that read
//! the same state before the first caller committed, or a client retry that
//! sends the same request again after a timeout. Every test asserts that the
//! contract's read-check-write guard picks exactly one winner, keeps the
//! version monotonic, and does not duplicate records or events.
//!
//! No new contract state is added by CAREER-119. Private content (resumes,
//! application answers, identity evidence, accommodations, interview notes,
//! private financial documents) stays off-chain.

pub mod fixture {
    use soroban_sdk::testutils::{Address as _, Ledger as _};
    use soroban_sdk::{Address, BytesN, Env, Vec};

    use career_candidate_dashboard::CareerCandidateDashboardClient;
    use career_credential_lifecycle::CareerCredentialLifecycleClient;
    use career_engagement_scheduling::CareerEngagementSchedulingClient;
    use career_interview_rescheduling::CareerInterviewReschedulingClient;
    use career_offer_acceptance_intent::CareerOfferAcceptanceIntentContractClient;
    use career_offer_drafts::CareerOfferDraftsClient;
    use career_stipend_releases::CareerStipendReleasesClient;
    use career_workflow_coordinator::CareerWorkflowCoordinatorClient;

    pub const START: u64 = 1_000;
    /// Larger than any intent expiry used below.
    pub const FAR_FUTURE: u64 = START + 10_000_000;

    pub struct World {
        pub env: Env,
        pub admin: Address,
        pub employer: Address,
        pub supervisor: Address,
        pub candidate: Address,
        pub candidate_b: Address,
        pub interviewer: Address,
        pub finance: Address,
        pub auditor: Address,
        pub stranger: Address,
        pub tenant: BytesN<32>,
        pub tenant_b: BytesN<32>,
        pub dashboard: CareerCandidateDashboardClient<'static>,
        pub dashboard_id: Address,
        pub credentials: CareerCredentialLifecycleClient<'static>,
        pub credentials_id: Address,
        pub scheduling: CareerEngagementSchedulingClient<'static>,
        pub scheduling_id: Address,
        pub rescheduling: CareerInterviewReschedulingClient<'static>,
        pub rescheduling_id: Address,
        pub acceptance: CareerOfferAcceptanceIntentContractClient<'static>,
        pub acceptance_id: Address,
        pub drafts: CareerOfferDraftsClient<'static>,
        pub drafts_id: Address,
        pub releases: CareerStipendReleasesClient<'static>,
        pub releases_id: Address,
        pub workflow: CareerWorkflowCoordinatorClient<'static>,
        pub workflow_id: Address,
    }

    impl World {
        pub fn new() -> World {
            let env = Env::default();
            env.mock_all_auths();
            env.ledger().set_timestamp(START);

            let admin = Address::generate(&env);
            let employer = Address::generate(&env);
            let supervisor = Address::generate(&env);
            let candidate = Address::generate(&env);
            let candidate_b = Address::generate(&env);
            let interviewer = Address::generate(&env);
            let finance = Address::generate(&env);
            let auditor = Address::generate(&env);
            let stranger = Address::generate(&env);

            let tenant = id(&env, 1);
            let tenant_b = id(&env, 2);

            let dashboard_id = env.register(career_candidate_dashboard::CareerCandidateDashboard, ());
            let dashboard = CareerCandidateDashboardClient::new(&env, &dashboard_id);

            let credentials_id = env.register(career_credential_lifecycle::CareerCredentialLifecycle, ());
            let credentials = CareerCredentialLifecycleClient::new(&env, &credentials_id);
            credentials.initialize(&admin);
            credentials.set_operator(&employer, &true);

            let scheduling_id =
                env.register(career_engagement_scheduling::CareerEngagementScheduling, ());
            let scheduling = CareerEngagementSchedulingClient::new(&env, &scheduling_id);
            scheduling.initialize(&admin);
            scheduling.set_operator(&interviewer, &true);

            let rescheduling_id =
                env.register(career_interview_rescheduling::CareerInterviewRescheduling, ());
            let rescheduling = CareerInterviewReschedulingClient::new(&env, &rescheduling_id);
            rescheduling.initialize(&admin);
            rescheduling.set_role(&admin, &candidate, &tenant, &career_interview_rescheduling::Role::Candidate, &true, &0);
            rescheduling.set_role(&admin, &interviewer, &tenant, &career_interview_rescheduling::Role::Interviewer, &true, &0);
            rescheduling.set_role(&admin, &employer, &tenant, &career_interview_rescheduling::Role::Coordinator, &true, &0);

            let acceptance_id = env.register(
                career_offer_acceptance_intent::CareerOfferAcceptanceIntentContract,
                (),
            );
            let acceptance = CareerOfferAcceptanceIntentContractClient::new(&env, &acceptance_id);
            acceptance.initialize(&admin);
            acceptance.grant_candidate(&admin, &tenant, &candidate);
            acceptance.grant_candidate(&admin, &tenant_b, &candidate_b);

            let drafts_id = env.register(career_offer_drafts::CareerOfferDrafts, ());
            let drafts = CareerOfferDraftsClient::new(&env, &drafts_id);
            drafts.initialize(&admin);
            drafts.set_role(&admin, &employer, &tenant, &career_offer_drafts::Role::Employer, &true, &0);
            drafts.set_role(&admin, &stranger, &tenant, &career_offer_drafts::Role::Signer, &true, &0);
            drafts.set_role(&admin, &auditor, &tenant, &career_offer_drafts::Role::Signer, &true, &0);

            let releases_id = env.register(career_stipend_releases::CareerStipendReleases, ());
            let releases = CareerStipendReleasesClient::new(&env, &releases_id);
            releases.initialize(&admin);
            releases.grant_role(&admin, &tenant, &finance, &career_stipend_releases::Role::FinanceAdmin);

            let workflow_id = env.register(career_workflow_coordinator::CareerWorkflowCoordinator, ());
            let workflow = CareerWorkflowCoordinatorClient::new(&env, &workflow_id);
            workflow.initialize(&admin);

            World {
                env,
                admin,
                employer,
                supervisor,
                candidate,
                candidate_b,
                interviewer,
                finance,
                auditor,
                stranger,
                tenant,
                tenant_b,
                dashboard,
                dashboard_id,
                credentials,
                credentials_id,
                scheduling,
                scheduling_id,
                rescheduling,
                rescheduling_id,
                acceptance,
                acceptance_id,
                drafts,
                drafts_id,
                releases,
                releases_id,
                workflow,
                workflow_id,
            }
        }

        pub fn bytes(&self, seed: u8) -> BytesN<32> {
            id(&self.env, seed)
        }

        pub fn window(&self, start: u64, end: u64) -> career_engagement_scheduling::Window {
            career_engagement_scheduling::Window { start, end }
        }

        pub fn draft_input(&self, offer: BytesN<32>, expires_at: u64) -> career_offer_drafts::OfferInput {
            career_offer_drafts::OfferInput {
                tenant: self.tenant.clone(),
                offer,
                employer_id: self.bytes(20),
                candidate_id: self.bytes(21),
                role_code: 7,
                compensation_hash: self.bytes(22),
                benefits_hash: self.bytes(23),
                location_code: 1,
                work_mode: 2,
                start_date: START + 1_000,
                conditions_hash: self.bytes(24),
                reason_hash: self.bytes(25),
                expires_at,
                threshold: 1,
            }
        }

        pub fn reschedule_input(
            &self,
            interview: BytesN<32>,
            proposal: BytesN<32>,
            expires_at: u64,
        ) -> career_interview_rescheduling::RescheduleInput {
            career_interview_rescheduling::RescheduleInput {
                tenant: self.tenant.clone(),
                interview,
                proposal,
                new_start: START + 1_000_000,
                reason_code: 2,
                reason_hash: self.bytes(30),
                conflict_hash: self.bytes(31),
                access_hash: self.bytes(32),
                calendar_hash: self.bytes(33),
                notice_hash: self.bytes(34),
                expires_at,
            }
        }

        pub fn schedule_request(
            &self,
            release_id: BytesN<32>,
            amount: i128,
            release_at: u64,
            challenge_end: u64,
        ) -> career_stipend_releases::ScheduleReleaseRequest {
            career_stipend_releases::ScheduleReleaseRequest {
                release_id,
                schedule_id: self.bytes(40),
                confirmation_id: self.bytes(41),
                installment_no: 1,
                amount,
                release_at,
                challenge_end,
                condition_hash: self.bytes(42),
                reason_hash: self.bytes(43),
                expected_version: 0,
            }
        }

        pub fn ids(&self) -> Vec<Address> {
            let mut v = Vec::new(&self.env);
            v.push_back(self.dashboard_id.clone());
            v.push_back(self.credentials_id.clone());
            v.push_back(self.scheduling_id.clone());
            v.push_back(self.rescheduling_id.clone());
            v.push_back(self.acceptance_id.clone());
            v.push_back(self.drafts_id.clone());
            v.push_back(self.releases_id.clone());
            v.push_back(self.workflow_id.clone());
            v
        }
    }

    pub fn id(env: &Env, seed: u8) -> BytesN<32> {
        let mut b = [0u8; 32];
        b[0] = seed;
        b[31] = seed ^ 0xA5;
        BytesN::from_array(env, &b)
    }
}
