# CAREER-087: Manage conditional offer requirements (On-chain)

## What this implements
Soroban privacy-minimized registry for conditional offer requirements:
- Tracks condition kind (background/credential/eligibility/reference/document), consent hash, due date, status, and restricted evidence hash.
- No private evidence, documents, or candidate PII on-chain; only hashes/IDs/status/timestamps.

## Lifecycle / state
- `PendingConsent -> Active` (candidate consent recorded) -> `InReview` -> `Satisfied/Failed/Waived/Expired`.
- Invalid/stale transitions rejected with stable errors (`InvalidState`, `VersionConflict`, `Expired`).
- Due-date guard prevents marking satisfied after due date.

## Authorization
- Deny-by-default: admin grants tenant-scoped Hiring/Compliance/Candidate roles.
- Candidate can record consent; Hiring/Compliance can update status; tenant boundaries enforced by keys.

## Replay / idempotency
- Request marker `(tenant, offer, request_id)` with base version + request hash prevents conflicting retries.
- Same request replay is idempotent.

## Privacy / security
- Restricted evidence is represented only by hash/reference.
- No private payloads in events/logs.

## Rollout / rollback
- Deploy, initialize, grant roles. Off-chain stores consent/evidence documents and maps to hashes.
- Rollback: stop writes; contract state remains auditable.

## Dependencies / cross-repo
- Corresponds to shared CAREER-087; off-chain owns document collection, consent UX, and verification workflows.
