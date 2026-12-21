#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const RECORD_MIN_TTL: u32 = 3_110_400;
const RECORD_MAX_TTL: u32 = 6_220_800;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    Unauthorized = 3,
    NotFound = 4,
    Conflict = 5,
    InvalidTransition = 6,
    InvalidInput = 7,
    ArithmeticOverflow = 8,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowStatus {
    Pending = 1,
    Active = 2,
    Completed = 3,
    Failed = 4,
    Compensated = 5,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowStep {
    Init = 1,
    Credential = 2,
    Offer = 3,
    Placement = 4,
    Escrow = 5,
    Stipend = 6,
    Dispute = 7,
    Revocation = 8,
    Done = 9,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Workflow {
    pub workflow_id: BytesN<32>,
    pub subject_id: BytesN<32>,
    pub status: WorkflowStatus,
    pub step: WorkflowStep,
    pub compensating: bool,
    pub retries: u32,
    pub version: u32,
    pub created_at: u64,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Workflow(BytesN<32>),
}

#[contract]
pub struct CareerCoordinator;

#[contractimpl]
impl CareerCoordinator {
    pub fn initialize(env: Env, admin: Address) -> Result<(), ContractError> {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(ContractError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().extend_ttl(RECORD_MIN_TTL, RECORD_MAX_TTL);
        Ok(())
    }

    pub fn init(env: Env, admin: Address) -> Result<(), ContractError> {
        Self::initialize(env, admin)
    }

    fn require_admin(env: &Env, caller: &Address) -> Result<(), ContractError> {
        caller.require_auth();
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(ContractError::NotInitialized)?;
        if &admin != caller {
            return Err(ContractError::Unauthorized);
        }
        Ok(())
    }

    pub fn create_workflow(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        subject_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let key = DataKey::Workflow(workflow_id.clone());
        let now = env.ledger().timestamp();
        if let Some(existing) = env.storage().persistent().get::<_, Workflow>(&key) {
            if existing.subject_id == subject_id {
                return Ok(());
            }
            return Err(ContractError::Conflict);
        }
        let wf = Workflow {
            workflow_id: workflow_id.clone(),
            subject_id,
            status: WorkflowStatus::Pending,
            step: WorkflowStep::Init,
            compensating: false,
            retries: 0,
            version: 1,
            created_at: now,
            updated_at: now,
        };
        env.storage().persistent().set(&key, &wf);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("WF_CREAT"),), (workflow_id,));
        Ok(())
    }

    pub fn start_workflow(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        subject_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::create_workflow(env, caller, workflow_id, subject_id)
    }

    pub fn create(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        subject_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::create_workflow(env, caller, workflow_id, subject_id)
    }

    pub fn start(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        subject_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::create_workflow(env, caller, workflow_id, subject_id)
    }

    pub fn advance(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        expected_step: WorkflowStep,
        next_step: WorkflowStep,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let key = DataKey::Workflow(workflow_id.clone());
        let mut wf: Workflow = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        if wf.status == WorkflowStatus::Completed || wf.status == WorkflowStatus::Compensated {
            return Ok(());
        }
        if wf.step != expected_step && wf.step != next_step {
            return Err(ContractError::InvalidTransition);
        }
        if wf.step == next_step {
            return Ok(());
        }
        wf.step = next_step;
        wf.status = WorkflowStatus::Active;
        wf.updated_at = env.ledger().timestamp();
        wf.version = wf.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        env.storage().persistent().set(&key, &wf);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("WF_ADV"),), (workflow_id, expected_step, next_step));
        Ok(())
    }

    pub fn advance_workflow(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        expected_step: WorkflowStep,
        next_step: WorkflowStep,
    ) -> Result<(), ContractError> {
        Self::advance(env, caller, workflow_id, expected_step, next_step)
    }

    pub fn transition(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        expected_step: WorkflowStep,
        next_step: WorkflowStep,
    ) -> Result<(), ContractError> {
        Self::advance(env, caller, workflow_id, expected_step, next_step)
    }

    pub fn move_to(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
        expected_step: WorkflowStep,
        next_step: WorkflowStep,
    ) -> Result<(), ContractError> {
        Self::advance(env, caller, workflow_id, expected_step, next_step)
    }

    pub fn complete(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let key = DataKey::Workflow(workflow_id.clone());
        let mut wf: Workflow = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        if wf.status == WorkflowStatus::Completed {
            return Ok(());
        }
        wf.status = WorkflowStatus::Completed;
        wf.step = WorkflowStep::Done;
        wf.updated_at = env.ledger().timestamp();
        wf.version = wf.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        env.storage().persistent().set(&key, &wf);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("WF_DONE"),), (workflow_id,));
        Ok(())
    }

    pub fn complete_workflow(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::complete(env, caller, workflow_id)
    }

    pub fn finalize(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::complete(env, caller, workflow_id)
    }

    pub fn fail(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let key = DataKey::Workflow(workflow_id.clone());
        let mut wf: Workflow = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        if wf.status == WorkflowStatus::Failed {
            return Ok(());
        }
        wf.status = WorkflowStatus::Failed;
        wf.updated_at = env.ledger().timestamp();
        wf.version = wf.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        env.storage().persistent().set(&key, &wf);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("WF_FAIL"),), (workflow_id,));
        Ok(())
    }

    pub fn compensate(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let key = DataKey::Workflow(workflow_id.clone());
        let mut wf: Workflow = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        if wf.status == WorkflowStatus::Compensated {
            return Ok(());
        }
        wf.status = WorkflowStatus::Compensated;
        wf.compensating = true;
        wf.updated_at = env.ledger().timestamp();
        wf.version = wf.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        env.storage().persistent().set(&key, &wf);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("WF_COMP"),), (workflow_id,));
        Ok(())
    }

    pub fn compensate_workflow(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::compensate(env, caller, workflow_id)
    }

    pub fn rollback(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::compensate(env, caller, workflow_id)
    }

    pub fn retry(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let key = DataKey::Workflow(workflow_id.clone());
        let mut wf: Workflow = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)?;
        wf.retries = wf.retries.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        wf.status = WorkflowStatus::Active;
        wf.updated_at = env.ledger().timestamp();
        wf.version = wf.version.checked_add(1).ok_or(ContractError::ArithmeticOverflow)?;
        env.storage().persistent().set(&key, &wf);
        env.storage().persistent().extend_ttl(&key, RECORD_MIN_TTL, RECORD_MAX_TTL);
        env.events().publish((symbol_short!("WF_RETRY"),), (workflow_id, wf.retries));
        Ok(())
    }

    pub fn retry_workflow(
        env: Env,
        caller: Address,
        workflow_id: BytesN<32>,
    ) -> Result<(), ContractError> {
        Self::retry(env, caller, workflow_id)
    }

    pub fn get_workflow(
        env: Env,
        workflow_id: BytesN<32>,
    ) -> Result<Workflow, ContractError> {
        let key = DataKey::Workflow(workflow_id);
        env.storage()
            .persistent()
            .get(&key)
            .ok_or(ContractError::NotFound)
    }

    pub fn get(
        env: Env,
        workflow_id: BytesN<32>,
    ) -> Result<Workflow, ContractError> {
        Self::get_workflow(env, workflow_id)
    }

    pub fn get_state(
        env: Env,
        workflow_id: BytesN<32>,
    ) -> Result<Workflow, ContractError> {
        Self::get_workflow(env, workflow_id)
    }

    pub fn is_complete(
        env: Env,
        workflow_id: BytesN<32>,
    ) -> bool {
        match Self::get_workflow(env, workflow_id) {
            Ok(wf) => wf.status == WorkflowStatus::Completed,
            Err(_) => false,
        }
    }

    pub fn is_completed(
        env: Env,
        workflow_id: BytesN<32>,
    ) -> bool {
        Self::is_complete(env, workflow_id)
    }

    pub fn version(_env: Env) -> u32 {
        1
    }
}

// CAREER-111: minimal career consent ledger entry (stub).
#[soroban_sdk::contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConsentEntry {
    pub subject: soroban_sdk::Address,
    pub purpose: soroban_sdk::Symbol,
    pub granted: bool,
    pub updated_at: u64,
}

// CAREER-110: minimal remedy/appeals flow record (stub).
#[soroban_sdk::contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppealRecord {
    pub appeal_id: soroban_sdk::BytesN<32>,
    pub claimant: soroban_sdk::Address,
    pub status: soroban_sdk::Symbol,
    pub updated_at: u64,
}

#[soroban_sdk::contractimpl]
impl CareerCoordinator {
    /// CAREER-111: record a consent decision.
    pub fn record_consent(env: soroban_sdk::Env, caller: soroban_sdk::Address, subject: soroban_sdk::Address, purpose: soroban_sdk::Symbol, granted: bool) -> Result<(), ContractError> {
        caller.require_auth();
        let admin: soroban_sdk::Address = env.storage().instance().get(&DataKey::Admin).ok_or(ContractError::Unauthorized)?;
        if caller != admin && caller != subject { return Err(ContractError::Unauthorized); }
        let entry = ConsentEntry { subject: subject.clone(), purpose: purpose.clone(), granted, updated_at: env.ledger().timestamp() };
        env.storage().persistent().set(&(soroban_sdk::symbol_short!("consent"), subject, purpose), &entry);
        Ok(())
    }

    /// CAREER-110: open a remedy/appeal record.
    pub fn open_appeal(env: soroban_sdk::Env, claimant: soroban_sdk::Address, appeal_id: soroban_sdk::BytesN<32>) -> Result<(), ContractError> {
        claimant.require_auth();
        if env.storage().persistent().has(&(soroban_sdk::symbol_short!("appeal"), appeal_id.clone())) {
            return Err(ContractError::InvalidState);
        }
        let rec = AppealRecord { appeal_id: appeal_id.clone(), claimant, status: soroban_sdk::symbol_short!("open"), updated_at: env.ledger().timestamp() };
        env.storage().persistent().set(&(soroban_sdk::symbol_short!("appeal"), appeal_id), &rec);
        Ok(())
    }
}
