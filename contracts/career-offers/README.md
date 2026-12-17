# Career Offers (On-chain)

Privacy-minimized Soroban primitives for the Career Launchpad Offers track.

## Scope

- **CAREER-088 (Placement records):** `activate_placement` creates an on-chain placement record from a signed/accepted offer. Stores only tenant/offer/placement IDs, participant addresses, role/terms/obligations/verification hashes, start timestamp, and lifecycle state.
- **CAREER-089 (Withdrawal/rescission):** `withdraw_or_rescind` enforces issuer authorization and valid state transitions, records reason code + reason/notice hashes, and appends immutable history actions. Duplicate/stale transitions are rejected.
- **CAREER-090 (Contract signing integration):** `record_signature_status` records e-signature provider callbacks as attestations (provider/envelope/document hashes, signer address, status, expiry, optional final artifact hash). No document bytes or signature payloads are stored.
- **CAREER-091 (Candidate offer export):** `record_export` records an authorized export receipt (scope offer IDs, manifest hash, requester, timestamp). The export package is generated off-chain over a secure channel and excludes internal notes by policy; on-chain record provides auditability and tenant-scoped verification.

## Privacy & Security Boundaries

- No resumes, application answers, identity evidence, accommodations, interview notes, private financial documents, offer text, or signature bytes are stored on-chain or emitted in events.
- Events contain IDs, addresses, status codes, versions, and hashes only.
- Authorization is deny-by-default: admin or tenant-scoped role grants (`Issuer`, `SignerOps`, `Exporter`) required; candidate may self-export.
- Tenant boundaries are enforced on all reads/writes; cross-tenant IDs do not resolve.
- Request IDs provide idempotency and conflict detection for issue/sign/withdraw/rescind/placement/export operations.

## Lifecycle / Errors

- Offer states: `Issued -> SigningPending/Signed/Withdrawn/Expired`, `Signed -> Accepted/Rescinded/Withdrawn`, terminal states reject further transitions.
- Signing statuses are recorded with monotonic versioning; terminal signing states cannot be regressed.
- Placement activation requires signed/accepted, non-expired offer and prevents duplicate placement per offer.
- Stable errors cover auth, tenant mismatch, not found, invalid state/input, expiry, request conflict, and history bounds.

## Storage / TTL

- Persistent records use bounded TTL extension (`RECORD_MIN_TTL`/`RECORD_MAX_TTL`).
- Offer history is capped (`MAX_HISTORY`) to bound storage growth.

## Tests

Deterministic Soroban unit tests cover:

- placement activation flow (CAREER-088)
- withdrawal/rescission authorization, state, and history (CAREER-089)
- signing callback attestation/idempotency (CAREER-090)
- export receipt recording and scoped reads (CAREER-091)
- deny-by-default auth and tenant boundary rejection
- request replay/idempotency and conflict rejection
- expiry rejection

## Rollout / Dependencies

- Depends on off-chain systems for document storage, e-signature provider integration, secure export delivery, and identity/tenant administration.
- Rollout: deploy contract, initialize admin, grant tenant roles, integrate off-chain services to use request IDs.
- Rollback: pause by revoking roles / stopping off-chain integrations; on-chain records remain auditable. No private payload migration required because only hashes/IDs are stored.
