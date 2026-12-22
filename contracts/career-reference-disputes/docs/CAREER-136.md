# CAREER-136 — Reference and Referral Dispute Resolution (On-chain)

## Overview

This document covers the on-chain Soroban contract `career-reference-disputes`
that implements the dispute primitives for CAREER-136. The contract tracks
dispute lifecycle, role-based authorization, evidence references, and remedy
authorizations. All private content (reference text, evidence files, identities,
payment details) stays off-chain; only SHA-256 commitments reach the ledger.

---

## Lifecycle states

```
Open ──→ Responded ──→ Resolved ──(terminal)
                           │
                       Appealed ──→ AppealReviewed ──→ Final (terminal)

Any non-terminal state ──→ Withdrawn (terminal, claimant only)
```

| State           | Who may enter it  | Notes                                      |
|-----------------|-------------------|--------------------------------------------|
| `Open`          | Claimant          | Created by `open_dispute`                  |
| `Responded`     | Respondent        | `respond`                                  |
| `Resolved`      | Arbitrator        | `resolve`; terminal unless appealed        |
| `Appealed`      | Claimant          | `submit_appeal`, only from `Resolved`      |
| `AppealReviewed`| Arbitrator        | `review_appeal`                            |
| `Final`         | Arbitrator        | `finalize`, after `AppealReviewed`         |
| `Withdrawn`     | Claimant          | `withdraw`, before `Resolved` or `Final`   |

Terminal states (`Resolved`, `Final`, `Withdrawn`) are immutable. Any write
attempt on a terminal record returns `AlreadyTerminal`.

---

## Dispute categories

| Code | Name          | Description                                              |
|------|---------------|----------------------------------------------------------|
| 1    | Correction    | Factual error in a reference or referral record          |
| 2    | Authorship    | Disputed authorship of a reference                       |
| 3    | Relationship  | Disputed claimed relationship between parties            |
| 4    | Attribution   | Work or achievement attributed to the wrong person       |
| 5    | Duplicate     | Duplicate record or double-submission                    |
| 6    | Fraud         | Fabricated, forged, or impersonated reference            |
| 7    | Eligibility   | Claimant disputes referral eligibility                   |
| 8    | Payment       | Referral payment amount or eligibility disputed          |
| 9    | Retaliation   | Reference or referral submitted in retaliation           |

---

## Authorization model

Authorization is **deny-by-default**. Every operation checks the caller's role
within the target tenant before anything else. A fresh tenant has no roles;
the global admin or a per-tenant admin must explicitly grant them.

| Role code | Name       | Permitted operations                               |
|-----------|------------|----------------------------------------------------|
| 1         | Claimant   | `open_dispute`, `submit_appeal`, `withdraw`, add evidence |
| 2         | Respondent | `respond`, add evidence                            |
| 3         | Arbitrator | `resolve`, `review_appeal`, `finalize`             |
| 4         | Admin      | `grant_role`, `revoke_role`, `set_deadline`        |

Roles are **tenant-scoped**: holding the Claimant role in tenant A does not
grant any access in tenant B.

---

## Idempotency and replay resistance

Every mutating call carries `expected_version: u32`:

- If `stored.version != expected_version` the call returns `VersionConflict`.
- If the resulting state already matches (same version, same status/hash), the
  call is a no-op and returns `Ok` — retries are safe.
- Events are only emitted on a real state change, so event consumers see at
  most one event per transition.

---

## Evidence references

Up to **20** evidence references may be attached per dispute. Each reference is
a `BytesN<32>` SHA-256 content hash. The sequence number is emitted in events;
the hash itself is not emitted, to prevent correlation.

Submitting the same hash twice is idempotent: the existing sequence number is
returned unchanged.

---

## Remedy authorization (Payment disputes)

A `Payment` dispute resolution requires a `RemedyInput` containing:
- `authorization_hash`: SHA-256 commitment to the off-chain remedy specification
  (amounts, conditions, routing — all private).
- `recipient`: the Address authorized to receive the remedy.

A monotonic `remedy_nonce` is stored on the dispute record. Each settlement
increments the nonce and stores a `RemedyRecord` keyed by `(tenant, dispute,
nonce)`. Attempting to store a remedy at a nonce that already exists returns
`RemedyAlreadySettled`. Actual token transfers happen off-chain or in a separate
escrow contract — this contract records the authorization only.

---

## Storage layout and TTL

| Key pattern                           | Storage tier | Min TTL    | Max TTL    |
|---------------------------------------|-------------|------------|------------|
| `DataKey::GlobalAdmin`                | Instance    | 3,110,400  | 6,220,800  |
| `DataKey::Initialized`                | Instance    | 3,110,400  | 6,220,800  |
| `DataKey::Dispute(tenant, id)`        | Persistent  | 3,110,400  | 6,220,800  |
| `DataKey::Remedy(tenant, id, nonce)`  | Persistent  | 3,110,400  | 6,220,800  |
| `DataKey::Role(tenant, addr, role)`   | Persistent  | 3,110,400  | 6,220,800  |
| `DataKey::EvidenceRef(tenant, id, h)` | Persistent  | 3,110,400  | 6,220,800  |
| `DataKey::EvidenceCount(tenant, id)`  | Persistent  | 3,110,400  | 6,220,800  |

TTLs are expressed in ledgers (~5 s/ledger):
- 3,110,400 ledgers ≈ 180 days
- 6,220,800 ledgers ≈ 360 days

Bump-to TTL is extended on every write that touches a key.

---

## Events

Events carry only structural identifiers, status codes, and version numbers.
No private content is included.

| Symbol     | Trigger                                         | Payload                             |
|------------|-------------------------------------------------|-------------------------------------|
| `RD_INIT`  | `initialize`                                    | `(admin,)`                          |
| `RD_RGRT`  | `grant_role`                                    | `(tenant_id, grantee, role_code)`   |
| `RD_RREV`  | `revoke_role`                                   | `(tenant_id, grantee, role_code)`   |
| `RD_OPEN`  | `open_dispute`                                  | `(tenant_id, dispute_id, category)` |
| `RD_RESP`  | `respond`                                       | `(tenant_id, dispute_id, version)`  |
| `RD_RSLV`  | `resolve`                                       | `(tenant_id, dispute_id, version)`  |
| `RD_RMED`  | `resolve` (with remedy)                         | `(tenant_id, dispute_id, nonce)`    |
| `RD_APPL`  | `submit_appeal`                                 | `(tenant_id, dispute_id, version)`  |
| `RD_ARVW`  | `review_appeal`                                 | `(tenant_id, dispute_id, version)`  |
| `RD_FINL`  | `finalize`                                      | `(tenant_id, dispute_id, version)`  |
| `RD_WDRW`  | `withdraw`                                      | `(tenant_id, dispute_id, version)`  |
| `RD_DLDL`  | `set_deadline`                                  | `(tenant_id, dispute_id, deadline)` |
| `RD_EVID`  | `add_evidence_ref`                              | `(tenant_id, dispute_id, sequence)` |

---

## Stable error codes

Error discriminants are fixed and must never change after deployment.

| Code | Name                 | Meaning                                              |
|------|----------------------|------------------------------------------------------|
| 1    | NotInitialized       | Contract not initialized                             |
| 2    | AlreadyInitialized   | `initialize` called a second time                    |
| 3    | Unauthorized         | Caller does not hold the required role               |
| 4    | NotFound             | Record does not exist                                |
| 5    | Conflict             | Dispute ID already exists with different claimant/category |
| 6    | VersionConflict      | `expected_version` does not match stored version     |
| 7    | InvalidTransition    | State machine does not permit this transition        |
| 8    | AlreadyTerminal      | Record is in a terminal state                        |
| 9    | InvalidInput         | A parameter value is out of range                    |
| 10   | DeadlineExpired      | Response or appeal deadline has passed               |
| 11   | RemedyRequired       | Payment dispute resolve missing `RemedyInput`        |
| 12   | RemedyAlreadySettled | Remedy nonce already used                            |
| 13   | CapExceeded          | Evidence reference cap (20) reached                  |
| 14   | ArithmeticOverflow   | Integer overflow detected                            |

---

## Privacy and retention boundaries

The following **must never** appear in storage, events, or logs:

- Reference text or referee narratives
- Candidate name, contact information, identity documents
- Dispute evidence file content, exhibit text, or descriptions
- Employer evaluation notes or internal assessments
- Payment amounts, account numbers, or routing information

What appears on-chain:
- SHA-256 commitments (`BytesN<32>`) to the above documents
- Status codes (integer enumerations)
- Addresses (Stellar account IDs)
- Timestamps and version numbers
- Nonce counters

Data retention: persistent records carry a 360-day max TTL. After expiry the
ledger removes them automatically. Historical verifiability is provided by the
fact that corrected or revoked outcomes leave the final version committed on the
ledger within their TTL window; long-term archival is the responsibility of
off-chain indexers.

---

## Accessibility

The contract exposes no UI. Frontend integrations should:
- Translate integer status and category codes to localized human-readable labels.
- Display dispute identifiers only as opaque tokens; never reconstruct or display
  raw reference record identifiers from their hashes.
- Surface error codes with actionable guidance (e.g. "Deadline has passed — the
  arbitrator must extend the deadline before a response can be submitted").

---

## Integration points

| System              | Interface                                                       |
|---------------------|-----------------------------------------------------------------|
| Off-chain indexer   | Subscribes to `RD_*` events; maintains full dispute history     |
| Reference service   | Produces `ref_id_hash`, `claim_hash`, `evidence_hash` off-chain |
| Escrow contract     | Reads `RemedyRecord.authorization_hash` to authorize payment    |
| Career workflow     | May advance workflow to `Dispute` step, then back when resolved |
| Identity service    | Caller addresses verified off-chain; no PII submitted on-chain  |

---

## Rollout and rollback

**Rollout (new deployment)**

1. Deploy `career-reference-disputes` WASM to testnet.
2. Call `initialize(admin)` once; the contract rejects further `initialize` calls.
3. Grant initial roles via `grant_role` for each tenant.
4. Smoke-test with the deterministic test suite (`cargo test -p career-reference-disputes`).
5. Deploy to mainnet following the same sequence.

**Rollback**

There is no in-place rollback. The upgrade path is:
1. Deploy a new version of the WASM.
2. Migrate existing open disputes by re-opening them in the new contract, signing
   the migration with the admin key.
3. The old contract can be left in place (records expire naturally) or the admin
   may mark it as deprecated by revoking all role grants.

Because terminal records (Resolved, Final, Withdrawn) are immutable on the old
contract, they remain historically verifiable regardless of migration.

---

## Migration

This is the initial deployment; no data migration from a predecessor is required.
Future migrations must:
- Assign a new `contract_version` constant.
- Document any storage key renames in this file.
- Not reuse existing error discriminants (extend at the end only).

---

## Corresponding work in other repositories

| Repository              | Work item       | Description                                              |
|-------------------------|-----------------|----------------------------------------------------------|
| chainVerse-backend      | CAREER-136-BE   | Dispute evidence storage, off-chain hash computation     |
| chainVerse-frontend     | CAREER-136-FE   | Dispute filing UI, status display, appeal workflow       |
| chainVerse-notifications| CAREER-136-NTF  | Email/push notifications on `RD_*` events (off-chain)   |
| chainVerse-indexer      | CAREER-136-IDX  | Event subscription and dispute history indexing          |
