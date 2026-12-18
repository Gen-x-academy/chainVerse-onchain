#![allow(dead_code)]

use soroban_sdk::{Bytes, BytesN, Env, Symbol};

/// Domain-separated payload for capstone signed intents (CAPSTONE-133).
/// Canonical encoding: tag || network_id || contract_name || function || tenant_id
/// || project_id || payload_hash || nonce || expires_at_ledger.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedIntentDomain {
    pub network_id: BytesN<32>,
    pub contract_name: Symbol,
    pub function_name: Symbol,
    pub tenant_id: BytesN<32>,
    pub project_id: BytesN<32>,
    pub payload_hash: BytesN<32>,
    pub nonce: BytesN<32>,
    pub expires_at_ledger: u32,
}

pub fn domain_hash(env: &Env, d: &SignedIntentDomain) -> BytesN<32> {
    let mut preimage = Bytes::new(env);
    preimage.append(&Bytes::from_slice(env, b"CAPSTONE_INTENT_V1"));
    preimage.append(&d.network_id.clone().into());
    let cname: Bytes = d.contract_name.clone().into();
    let fname: Bytes = d.function_name.clone().into();
    preimage.append(&cname);
    preimage.append(&fname);
    preimage.append(&d.tenant_id.clone().into());
    preimage.append(&d.project_id.clone().into());
    preimage.append(&d.payload_hash.clone().into());
    preimage.append(&d.nonce.clone().into());
    let mut ledger_bytes = [0u8; 4];
    ledger_bytes.copy_from_slice(&d.expires_at_ledger.to_be_bytes());
    preimage.append(&Bytes::from_slice(env, &ledger_bytes));
    env.crypto().sha256(&preimage).into()
}
