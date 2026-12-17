# CAREER-086: Support offer decline and counterproposal (On-chain)

## What this implements
Soroban privacy-minimized append-only registry for offer decline/counterproposal/response events.
- Stores hashes/IDs/deadlines/visibility/outcome/actor only. No private negotiation text.
- Counterproposals are versioned entries (separate `entry_id`s). Responses are appended as linked entries.

## Lifecycle / state
- `record_decline`: appends a Declined entry.
- `record_counterproposal`: appends Pending counterproposal with optional deadline and terms hash.
- `record_response`: appends Accepted/Rejected/Declined/Expired response linked to counterproposal; resolved marker prevents duplicate responses.
- History is append-only (existing entries are not overwritten).

## Authorization
- Deny-by-default: admin grants tenant-scoped Employer/Candidate roles.
- Tenant boundary enforced in all keys.

## Replay / idempotency
- Request marker `(tenant, offer, request_id, request_hash)` prevents conflicting duplicate mutations.
- Entry IDs are unique; duplicates rejected.

## Privacy / security
- No private payloads in storage/events; only hashes/IDs/status.
- Visibility modeled as `EmployerCandidateOnly` metadata.

## Rollout / rollback
- Deploy, initialize, grant roles. Off-chain keeps full negotiation content; chain stores verifiable commitments/history.
- Rollback: stop writes; existing append-only history remains auditable.

## Dependencies / cross-repo
- Corresponds to shared CAREER-086; off-chain handles messaging UI, notifications, and document storage.
