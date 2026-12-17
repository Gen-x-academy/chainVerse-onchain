# CAREER-084: Version and approve offer terms (On-chain)

## What this implements
Soroban privacy-minimized registry/attestation primitive for offer term versions and role approvals:
- Stores only `terms_hash` (off-chain terms document), IDs, actor, timestamps, version, and approval mask.
- No offer text, compensation amounts, PII, or private documents on-chain or in events.

## Lifecycle / state
- `Draft/PendingApproval -> Approved` as required role approvals are recorded for the current version.
- Material change = new `terms_hash` submitted with `expected_version` => version bumps and approvals reset (re-approval required).
- Stale/invalid transitions rejected with stable errors (`VersionConflict`, `InvalidState`, `RequestConflict`).

## Authorization
- Deny-by-default: admin grants per-tenant roles (Hiring, Compensation, Finance, Legal, Executive).
- Tenant boundary enforced by `(tenant_id, offer_id)` keying and tenant-scoped role grants.
- Only configured approval roles can submit/approve.

## Replay / idempotency
- `request_id + request_hash + base_version` marker prevents duplicate/conflicting replayed mutations.
- Same request replay returns the original result (no duplicate state change).

## Privacy / security
- Private payloads remain off-chain; only hashes/IDs emitted.
- No protected attributes used for ranking/screening.
- Events carry IDs, hashes, actor, version/state only.

## Rollout / rollback
- Deploy new contract; initialize admin; grant tenant roles.
- Rollback: stop granting/using contract; off-chain systems treat prior approved version as authoritative per audit log.
- Compatible with parallel off-chain offer workflow; contract is source of truth for version/approval state.

## Dependencies / cross-repo
- Corresponds to shared CAREER-084 work item; off-chain services own offer drafting, document storage, and notifications.
