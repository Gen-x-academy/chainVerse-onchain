#![no_std]

mod errors;
mod storage;
#[cfg(test)]
mod test;
mod types;

pub use errors::ContractError;
pub use types::{FraudSignal, FraudSignalSummary, SignalCategory, SignalStatus};

use soroban_sdk::{contract, contractimpl, symbol_short, Address, BytesN, Env, String};

use storage::{
    assert_not_paused, bump_instance, get_signal, require_admin, require_detector,
    require_reviewer, save_signal, set_admin, set_detector, set_paused, set_reviewer,
    signal_exists,
};
use types::{FraudSignal as FS, FraudSignalSummary as FSS, SignalStatus as SS};

const MAX_APP_ID_BYTES: u32 = 64;
const MAX_DESCRIPTION_BYTES: u32 = 512;
const MAX_EVIDENCE_REF_BYTES: u32 = 256;
const MAX_NOTES_BYTES: u32 = 1_024;

#[contract]
pub struct CareerFraudDetection;

#[contractimpl]
impl CareerFraudDetection {
    pub fn init(
        env: Env,
        admin: Address,
        detector: Address,
        reviewer: Address,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        if storage::get_admin(&env).is_some() {
            return Err(ContractError::AlreadyInitialized);
        }
        admin.require_auth();
        set_admin(&env, &admin);
        set_detector(&env, &detector);
        set_reviewer(&env, &reviewer);
        set_paused(&env, false);

        env.events()
            .publish((symbol_short!("FS_INIT"),), (admin, detector, reviewer));
        Ok(())
    }

    pub fn raise_signal(
        env: Env,
        caller: Address,
        app_id: String,
        category: SignalCategory,
        description: String,
        evidence_ref: String,
        risk_score: u32,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        assert_not_paused(&env)?;
        require_detector(&env, &caller)?;

        if app_id.len() > MAX_APP_ID_BYTES {
            return Err(ContractError::AppIdTooLong);
        }
        if description.len() > MAX_DESCRIPTION_BYTES {
            return Err(ContractError::DescriptionTooLong);
        }
        if evidence_ref.len() > MAX_EVIDENCE_REF_BYTES {
            return Err(ContractError::EvidenceRefTooLong);
        }
        if risk_score > 100 {
            return Err(ContractError::InvalidScore);
        }

        if signal_exists(&env, &app_id) {
            let existing = get_signal(&env, &app_id).unwrap();
            if existing.category == category
                && existing.description == description
                && existing.evidence_ref == evidence_ref
                && existing.risk_score == risk_score
                && existing.raised_by == caller
            {
                return Ok(());
            }
            return Err(ContractError::SignalAlreadyExists);
        }

        let now = env.ledger().timestamp();
        let sig = FS {
            app_id: app_id.clone(),
            category: category.clone(),
            status: SS::Flagged,
            description,
            evidence_ref,
            risk_score,
            raised_by: caller.clone(),
            raised_at: now,
            reviewer: None,
            reviewer_notes: String::from_str(&env, ""),
            reviewed_at: 0,
            has_appeal: false,
            appeal_statement: String::from_str(&env, ""),
            appealed_at: 0,
            version: 1,
        };
        save_signal(&env, &sig);

        env.events().publish(
            (symbol_short!("FS_RAIS"),),
            (app_id, category, risk_score, caller, now),
        );
        Ok(())
    }

    pub fn update_signal(
        env: Env,
        caller: Address,
        app_id: String,
        evidence_ref: String,
        risk_score: u32,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        assert_not_paused(&env)?;
        require_detector(&env, &caller)?;

        if evidence_ref.len() > MAX_EVIDENCE_REF_BYTES {
            return Err(ContractError::EvidenceRefTooLong);
        }
        if risk_score > 100 {
            return Err(ContractError::InvalidScore);
        }

        let mut sig = get_signal(&env, &app_id).ok_or(ContractError::SignalNotFound)?;
        sig.evidence_ref = evidence_ref.clone();
        sig.risk_score = risk_score;
        sig.version = sig.version.checked_add(1).unwrap_or(sig.version);
        save_signal(&env, &sig);

        env.events()
            .publish((symbol_short!("FS_UPDT"),), (app_id, risk_score, caller));
        Ok(())
    }

    pub fn resolve_signal(
        env: Env,
        caller: Address,
        app_id: String,
        resolved_status: SignalStatus,
        notes: String,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        assert_not_paused(&env)?;
        require_reviewer(&env, &caller)?;

        if notes.len() > MAX_NOTES_BYTES {
            return Err(ContractError::NotesTooLong);
        }

        let mut sig = get_signal(&env, &app_id).ok_or(ContractError::SignalNotFound)?;

        if sig.status != SS::Flagged && sig.status != SS::UnderAppeal {
            return Err(ContractError::SignalNotFlagged);
        }

        let allowed = matches!(
            resolved_status,
            SS::Confirmed | SS::Dismissed | SS::AppealUpheld | SS::AppealRejected
        );
        if !allowed {
            return Err(ContractError::Unauthorized);
        }

        sig.status = resolved_status.clone();
        sig.reviewer = Some(caller.clone());
        sig.reviewer_notes = notes;
        sig.reviewed_at = env.ledger().timestamp();
        sig.version = sig.version.checked_add(1).unwrap_or(sig.version);
        save_signal(&env, &sig);

        env.events().publish(
            (symbol_short!("FS_RESV"),),
            (app_id, resolved_status, caller, sig.reviewed_at),
        );
        Ok(())
    }

    pub fn file_appeal(
        env: Env,
        caller: Address,
        app_id: String,
        appeal_statement: String,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        assert_not_paused(&env)?;
        require_admin(&env, &caller)?;

        if appeal_statement.len() > MAX_NOTES_BYTES {
            return Err(ContractError::NotesTooLong);
        }

        let mut sig = get_signal(&env, &app_id).ok_or(ContractError::SignalNotFound)?;
        if sig.has_appeal {
            return Err(ContractError::AppealAlreadyFiled);
        }

        let now = env.ledger().timestamp();
        sig.has_appeal = true;
        sig.appeal_statement = appeal_statement;
        sig.appealed_at = now;
        sig.status = SS::UnderAppeal;
        sig.version = sig.version.checked_add(1).unwrap_or(sig.version);
        save_signal(&env, &sig);

        env.events()
            .publish((symbol_short!("FS_APPL"),), (app_id, caller, now));
        Ok(())
    }

    pub fn get_signal_summary(
        env: Env,
        app_id: String,
    ) -> Result<FraudSignalSummary, ContractError> {
        bump_instance(&env);
        let sig = get_signal(&env, &app_id).ok_or(ContractError::SignalNotFound)?;
        Ok(FSS {
            app_id: sig.app_id,
            category: sig.category,
            status: sig.status,
            description: sig.description,
            risk_score: sig.risk_score,
            raised_at: sig.raised_at,
            reviewed_at: sig.reviewed_at,
            has_appeal: sig.has_appeal,
            version: sig.version,
        })
    }

    pub fn get_signal_full(env: Env, app_id: String) -> Result<FraudSignal, ContractError> {
        bump_instance(&env);
        get_signal(&env, &app_id).ok_or(ContractError::SignalNotFound)
    }

    pub fn paused(env: Env) -> bool {
        bump_instance(&env);
        storage::is_paused(&env)
    }

    pub fn pause(env: Env, caller: Address) -> Result<(), ContractError> {
        bump_instance(&env);
        require_admin(&env, &caller)?;
        set_paused(&env, true);
        env.events().publish((symbol_short!("FS_PAUS"),), caller);
        Ok(())
    }

    pub fn unpause(env: Env, caller: Address) -> Result<(), ContractError> {
        bump_instance(&env);
        require_admin(&env, &caller)?;
        set_paused(&env, false);
        env.events().publish((symbol_short!("FS_UPAU"),), caller);
        Ok(())
    }

    pub fn set_detector(
        env: Env,
        caller: Address,
        new_detector: Address,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        require_admin(&env, &caller)?;
        set_detector(&env, &new_detector);
        env.events()
            .publish((symbol_short!("FS_SDET"),), (caller, new_detector));
        Ok(())
    }

    pub fn set_reviewer(
        env: Env,
        caller: Address,
        new_reviewer: Address,
    ) -> Result<(), ContractError> {
        bump_instance(&env);
        require_admin(&env, &caller)?;
        set_reviewer(&env, &new_reviewer);
        env.events()
            .publish((symbol_short!("FS_SRVW"),), (caller, new_reviewer));
        Ok(())
    }

    pub fn upgrade(
        env: Env,
        caller: Address,
        new_wasm_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        require_admin(&env, &caller)?;
        env.deployer()
            .update_current_contract_wasm(new_wasm_hash.clone());
        env.events()
            .publish((symbol_short!("FS_UPGD"),), new_wasm_hash);
        Ok(())
    }
}
