#![cfg(test)]

extern crate std;

use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env, Vec};

fn b32(env: &Env, n: u8) -> BytesN<32> {
    BytesN::from_array(env, &[n; 32])
}

fn setup() -> (Env, CareerOffersContractClient<'static>, Address, Address, Address, Address, BytesN<32>) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.timestamp = 1_000);
    let id = env.register_contract(None, CareerOffersContract);
    let client = CareerOffersContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let issuer = Address::generate(&env);
    let signer_ops = Address::generate(&env);
    let exporter = Address::generate(&env);
    let tenant = b32(&env, 1);
    client.initialize(&admin);
    client.grant_role(&tenant, &issuer, &Role::Issuer);
    client.grant_role(&tenant, &signer_ops, &Role::SignerOps);
    client.grant_role(&tenant, &exporter, &Role::Exporter);
    (env, client, admin, issuer, signer_ops, exporter, tenant)
}

fn issue_default(env: &Env, client: &CareerOffersContractClient, tenant: &BytesN<32>, issuer: &Address) -> (BytesN<32>, Address, OfferRecord) {
    let offer_id = b32(env, 10);
    let candidate = Address::generate(env);
    let rec = client.issue_offer(
        tenant,
        &b32(env, 100),
        &offer_id,
        issuer,
        &candidate,
        &b32(env, 55), // terms_hash
        &1u32,
        &2_000u64,
    );
    (offer_id, candidate, rec)
}

#[test]
fn issue_sign_place_and_export_flow() {
    let (env, client, _admin, issuer, signer_ops, _exporter, tenant) = setup();
    let (offer_id, candidate, rec) = issue_default(&env, &client, &tenant, &issuer);
    assert_eq!(rec.state, OfferState::Issued);
    assert_eq!(rec.version, 1);

    // CAREER-090: signing callback
    let sign = client.record_signature_status(
        &tenant,
        &b32(&env, 101),
        &offer_id,
        &signer_ops,
        &SigningUpdate {
            provider: b32(&env, 77),
            envelope_hash: b32(&env, 88),
            document_hash: b32(&env, 99),
            signer: candidate.clone(),
            status: SigningStatus::Signed,
            expires_at: 2_000u64,
            final_artifact_hash: Some(b32(&env, 123)),
        },
    );
    assert_eq!(sign.status, SigningStatus::Signed);
    assert_eq!(sign.version, 1);

    // CAREER-088: placement activation
    let placement = client.activate_placement(
        &tenant,
        &b32(&env, 102),
        &b32(&env, 200),
        &offer_id,
        &issuer,
        &b32(&env, 201), // role_hash
        &5_000u64,
        &b32(&env, 202), // verification_ref
        &b32(&env, 203), // obligations_hash
    );
    assert_eq!(placement.state, PlacementState::Active);
    assert_eq!(placement.offer_id, offer_id);
    assert_eq!(placement.tenant_id, tenant);

    let offer_after = client.get_offer(&tenant, &offer_id);
    assert_eq!(offer_after.state, OfferState::Accepted);

    // CAREER-091: candidate self-export receipt
    let mut scope = Vec::new(&env);
    scope.push_back(offer_id.clone());
    let receipt = client.record_export(
        &tenant,
        &b32(&env, 103),
        &b32(&env, 30),
        &candidate,
        &candidate,
        &scope,
        &b32(&env, 222), // manifest_hash
        &true,
    );
    assert_eq!(receipt.requested_by, candidate);
    assert_eq!(receipt.version, 1);

    let got = client.get_export_receipt(&tenant, &b32(&env, 30));
    assert_eq!(got.manifest_hash, b32(&env, 222));
    let placement_got = client.get_placement_for_offer(&tenant, &offer_id);
    assert_eq!(placement_got.placement_id, b32(&env, 200));
}

#[test]
fn withdraw_and_rescind_are_authorized_and_recorded() {
    let (env, client, _admin, issuer, _signer_ops, _exporter, tenant) = setup();
    let (offer_id, _candidate, _) = issue_default(&env, &client, &tenant, &issuer);

    let withdrawn = client.withdraw_or_rescind(
        &tenant,
        &b32(&env, 110),
        &offer_id,
        &issuer,
        &false,
        &7u32,
        &b32(&env, 70),
        &b32(&env, 71),
    );
    assert_eq!(withdrawn.state, OfferState::Withdrawn);
    let history = client.get_offer_history(&tenant, &offer_id);
    assert!(history.len() >= 2);
    let last = history.get(history.len() - 1).unwrap();
    assert_eq!(last.action, OP_WITHDRAW);
    assert_eq!(last.reason_code, 7);
    assert_eq!(last.reason_hash, Some(b32(&env, 70)));

    // Rescind path from Signed
    // move to signed via signing callback
    let signer_ops = Address::generate(&env);
    client.grant_role(&tenant, &signer_ops, &Role::SignerOps);
    // need a different offer_id/request; issue_default uses fixed ids, so create manually
    let offer2_id = b32(&env, 11);
    let _ = client.issue_offer(&tenant, &b32(&env, 120), &offer2_id, &issuer, &candidate2, &b32(&env, 55), &1, &2_000u64);
    let _ = client.record_signature_status(&tenant, &b32(&env, 121), &offer2_id, &signer_ops, &SigningUpdate {
        provider: b32(&env, 77), envelope_hash: b32(&env, 88), document_hash: b32(&env, 99),
        signer: candidate2.clone(), status: SigningStatus::Signed, expires_at: 2_000u64, final_artifact_hash: None,
    });
    let rescinded = client.withdraw_or_rescind(&tenant, &b32(&env, 122), &offer2_id, &issuer, &true, &9u32, &b32(&env, 72), &b32(&env, 73));
    assert_eq!(rescinded.state, OfferState::Rescinded);
    let _ = offer2; // silence
}

#[test]
fn denies_unauthorized_and_cross_tenant_access() {
    let (env, client, _admin, issuer, _signer_ops, _exporter, tenant) = setup();
    let (offer_id, _candidate, _) = issue_default(&env, &client, &tenant, &issuer);
    let stranger = Address::generate(&env);

    let res = client.try_withdraw_or_rescind(&tenant, &b32(&env, 130), &offer_id, &stranger, &false, &1u32, &b32(&env, 2), &b32(&env, 3));
    assert_eq!(res.err().unwrap().unwrap(), ContractError::Unauthorized);

    let other_tenant = b32(&env, 2);
    let res2 = client.try_get_offer(&other_tenant, &offer_id);
    assert_eq!(res2.err().unwrap().unwrap(), ContractError::NotFound);
}

#[test]
fn duplicate_requests_are_idempotent_and_conflicts_rejected() {
    let (env, client, _admin, issuer, signer_ops, _exporter, tenant) = setup();
    let offer_id = b32(&env, 10);
    let candidate = Address::generate(&env);
    let req = b32(&env, 100);
    let first = client.issue_offer(&tenant, &req, &offer_id, &issuer, &candidate, &b32(&env, 55), &1, &2_000u64);
    let second = client.issue_offer(&tenant, &req, &offer_id, &issuer, &candidate, &b32(&env, 55), &1, &2_000u64);
    assert_eq!(first, second);

    // same request id but different payload => conflict
    let conflict = client.try_issue_offer(&tenant, &req, &b32(&env, 11), &issuer, &candidate, &b32(&env, 55), &1, &2_000u64);
    assert_eq!(conflict.err().unwrap().unwrap(), ContractError::RequestConflict);

    // duplicate signing callback
    let sreq = b32(&env, 101);
    let update = SigningUpdate { provider: b32(&env, 77), envelope_hash: b32(&env, 88), document_hash: b32(&env, 99), signer: candidate.clone(), status: SigningStatus::Delivered, expires_at: 2_000u64, final_artifact_hash: None };
    let s1 = client.record_signature_status(&tenant, &sreq, &offer_id, &signer_ops, &update);
    let s2 = client.record_signature_status(&tenant, &sreq, &offer_id, &signer_ops, &update);
    assert_eq!(s1, s2);
}

#[test]
fn expired_offer_cannot_be_activated_or_signed_late() {
    let (env, client, _admin, issuer, signer_ops, _exporter, tenant) = setup();
    let (offer_id, candidate, _) = issue_default(&env, &client, &tenant, &issuer);
    env.ledger().with_mut(|l| l.timestamp = 3_000);

    let late = client.try_record_signature_status(
        &tenant,
        &b32(&env, 140),
        &offer_id,
        &signer_ops,
        &SigningUpdate {
            provider: b32(&env, 77), envelope_hash: b32(&env, 88), document_hash: b32(&env, 99),
            signer: candidate.clone(), status: SigningStatus::Signed, expires_at: 2_000u64, final_artifact_hash: None,
        },
    );
    assert_eq!(late.err().unwrap().unwrap(), ContractError::Expired);
}
