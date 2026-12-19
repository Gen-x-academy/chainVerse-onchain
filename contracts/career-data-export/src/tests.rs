use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, BytesN, Env};

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

struct F<'a> {
    env: Env,
    c: CareerDataExportClient<'a>,
    op: Address,
    subject: Address,
}

fn h(env: &Env, n: u8) -> BytesN<32> { BytesN::from_array(env, &[n; 32]) }

fn setup<'a>() -> F<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(CareerDataExport, ());
    let c = CareerDataExportClient::new(&env, &id);
    let admin = Address::generate(&env);
    let op = Address::generate(&env);
    let subject = Address::generate(&env);
    c.initialize(&admin);
    c.set_operator(&admin, &op, &true);
    F { env, c, op, subject }
}

fn request(f: &F, id: u8, nonce: u64) -> ExportRecord {
    f.c.request_export(&f.subject, &h(&f.env, id), &h(&f.env, 0xA0), &Format::Json, &nonce, &(NOW + DAY))
}

#[test]
fn full_lifecycle_with_audit_chain() {
    let f = setup();
    let r = request(&f, 1, 0);
    assert_eq!(r.status, ExportStatus::Requested);
    assert_eq!(r.version, 1);
    assert_eq!(f.c.open_exports(&f.subject), 1);
    let ready = f.c.mark_ready(&f.op, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB0), &1);
    assert_eq!(ready.status, ExportStatus::Ready);
    assert_ne!(ready.audit_head, r.audit_head);
    let ack = f.c.acknowledge(&f.subject, &h(&f.env, 1), &h(&f.env, 0xC0), &2);
    assert_eq!(ack.status, ExportStatus::Acknowledged);
    assert_ne!(ack.audit_head, ready.audit_head);
    assert_eq!(ack.version, 3);
    assert_eq!(f.c.audit_count(&f.subject), 3);
    assert_eq!(f.c.open_exports(&f.subject), 0);
}

#[test]
fn request_is_idempotent_and_does_not_consume_nonce_twice() {
    let f = setup();
    let a = request(&f, 1, 0);
    let b = request(&f, 1, 0);
    assert_eq!(a, b);
    assert_eq!(f.c.next_nonce(&f.subject), 1);
    assert_eq!(f.c.open_exports(&f.subject), 1);
    assert_eq!(f.c.audit_count(&f.subject), 1);
}

#[test]
fn conflicting_reuse_of_export_id_rejected() {
    let f = setup();
    request(&f, 1, 0);
    let err = f.c.try_request_export(&f.subject, &h(&f.env, 1), &h(&f.env, 0xFF), &Format::Json, &1, &(NOW + DAY)).unwrap_err().unwrap();
    assert_eq!(err, Error::AlreadyExists);
}

#[test]
fn replay_with_stale_or_skipped_nonce_rejected() {
    let f = setup();
    request(&f, 1, 0);
    // captured request replayed under a new export id with the old nonce
    let err = f.c.try_request_export(&f.subject, &h(&f.env, 2), &h(&f.env, 0xA0), &Format::Json, &0, &(NOW + DAY)).unwrap_err().unwrap();
    assert_eq!(err, Error::BadNonce);
    let err = f.c.try_request_export(&f.subject, &h(&f.env, 2), &h(&f.env, 0xA0), &Format::Json, &9, &(NOW + DAY)).unwrap_err().unwrap();
    assert_eq!(err, Error::BadNonce);
    request(&f, 2, 1);
}

#[test]
fn expiry_and_input_bounds() {
    let f = setup();
    let id = h(&f.env, 1);
    let scope = h(&f.env, 0xA0);
    assert_eq!(f.c.try_request_export(&f.subject, &id, &scope, &Format::Csv, &0, &NOW).unwrap_err().unwrap(), Error::Expired);
    assert_eq!(f.c.try_request_export(&f.subject, &id, &scope, &Format::Csv, &0, &(NOW + MAX_EXPORT_SECONDS + 1)).unwrap_err().unwrap(), Error::InvalidInput);
    let zero = BytesN::from_array(&f.env, &[0u8; 32]);
    assert_eq!(f.c.try_request_export(&f.subject, &id, &zero, &Format::Pdf, &0, &(NOW + DAY)).unwrap_err().unwrap(), Error::InvalidInput);
}

#[test]
fn only_operators_mark_ready_and_only_subject_acknowledges() {
    let f = setup();
    request(&f, 1, 0);
    let stranger = Address::generate(&f.env);
    let err = f.c.try_mark_ready(&stranger, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB0), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::Unauthorized);
    // acknowledging before ready is an invalid transition
    let err = f.c.try_acknowledge(&f.subject, &h(&f.env, 1), &h(&f.env, 0xC0), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidState);
    // another subject's export id is not reachable (tenant/subject isolation)
    let other = Address::generate(&f.env);
    let err = f.c.try_acknowledge(&other, &h(&f.env, 1), &h(&f.env, 0xC0), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::NotFound);
}

#[test]
fn state_transitions_are_idempotent_and_versioned() {
    let f = setup();
    request(&f, 1, 0);
    let a = f.c.mark_ready(&f.op, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB0), &1);
    let b = f.c.mark_ready(&f.op, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB0), &1);
    assert_eq!(a, b);
    assert_eq!(f.c.audit_count(&f.subject), 2);
    // different manifest at a stale version conflicts
    let err = f.c.try_mark_ready(&f.op, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB1), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::VersionConflict);
}

#[test]
fn expired_exports_cannot_progress() {
    let f = setup();
    request(&f, 1, 0);
    f.env.ledger().set_timestamp(NOW + DAY);
    let err = f.c.try_mark_ready(&f.op, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB0), &1).unwrap_err().unwrap();
    assert_eq!(err, Error::Expired);
}

#[test]
fn revoke_is_idempotent_and_frees_capacity() {
    let f = setup();
    request(&f, 1, 0);
    let r = f.c.revoke(&f.subject, &h(&f.env, 1));
    assert_eq!(r.status, ExportStatus::Revoked);
    let again = f.c.revoke(&f.subject, &h(&f.env, 1));
    assert_eq!(r, again);
    assert_eq!(f.c.open_exports(&f.subject), 0);
    let err = f.c.try_mark_ready(&f.op, &f.subject, &h(&f.env, 1), &h(&f.env, 0xB0), &r.version).unwrap_err().unwrap();
    assert_eq!(err, Error::InvalidState);
    // an acknowledged export cannot be revoked
    request(&f, 2, 1);
    f.c.mark_ready(&f.op, &f.subject, &h(&f.env, 2), &h(&f.env, 0xB0), &1);
    f.c.acknowledge(&f.subject, &h(&f.env, 2), &h(&f.env, 0xC0), &2);
    assert_eq!(f.c.try_revoke(&f.subject, &h(&f.env, 2)).unwrap_err().unwrap(), Error::InvalidState);
}

#[test]
fn open_export_cap_enforced() {
    let f = setup();
    for i in 0..MAX_OPEN_EXPORTS {
        request(&f, (i + 1) as u8, i as u64);
    }
    let err = f.c.try_request_export(&f.subject, &h(&f.env, 99), &h(&f.env, 0xA0), &Format::Json, &(MAX_OPEN_EXPORTS as u64), &(NOW + DAY)).unwrap_err().unwrap();
    assert_eq!(err, Error::CapExceeded);
}

#[test]
fn subjects_do_not_share_nonces() {
    let f = setup();
    let other = Address::generate(&f.env);
    request(&f, 1, 0);
    assert_eq!(f.c.next_nonce(&other), 0);
    f.c.request_export(&other, &h(&f.env, 1), &h(&f.env, 0xA0), &Format::Json, &0, &(NOW + DAY));
    assert!(f.c.get_export(&other, &h(&f.env, 1)).is_some());
}
