# Career Safety Contract

Privacy-minimized Soroban contract for ChainVerse Career marketplace safety
primitives (CAREER-102..105).

## Scope

- **CAREER-102 — Abuse reports:** categorized employer/recruiter abuse reports
  (`scam`, `discrimination`, `harassment`, `fees`, `unsafe_interview`,
  `impersonation`, `privacy`, `misleading_role`) with tenant-scoped reporter
  authorization and idempotent filing.
- **CAREER-103 — Case triage:** safeguarding cases routed by severity, age-policy
  / financial / jurisdiction / conflict flags, responder SLA bucket, and
  escalation timers. Supports open, triage, escalate, close lifecycle.
- **CAREER-104 — Protective measures:** scoped protective actions (discovery,
  outreach, applications, interviews, offers, payouts, account access) with
  operator authority, rationale commitment, mandatory expiry, and lift/expire
  transitions.
- **CAREER-105 — Dispute resolution:** marketplace disputes for offers,
  credentials, payments, and conduct with claims, responses, evidence
  commitments, deadlines, outcomes, appeals, and idempotent final remedies.

## Privacy and data minimization

- No resumes, application answers, identity evidence, accommodations, interview
  notes, chat transcripts, or private financial documents are stored on-chain.
- On-chain state is limited to IDs, actor addresses, bounded commitments/hashes,
  category/scope codes, timestamps, versions, and counters.
- Events emit only IDs, state, and version (no PII, no private payloads).

## Authorization and safety

- Deny-by-default: all mutating actions require an explicit tenant-scoped role.
- Admin manages roles (`grant_role` / `revoke_role`) per tenant.
- Tenant/project/record IDs scope all records; roles do not cross tenants.
- Request IDs + input hashes provide idempotency and conflict detection for
  retries/concurrent submissions.

## Lifecycle / errors

- Invalid transitions, stale versions, expired deadlines/windows, missing roles,
  invalid categories/scopes, and request hash conflicts fail with stable
  `ContractError` codes.
- State transitions record actor (subject/caller), timestamps, and version.

## Storage and TTL

- Records are persistent with bounded TTL extension (`RECORD_MIN_TTL` /
  `RECORD_MAX_TTL`).
- Idempotency receipts are temporary with the same TTL window.

## Testing

Deterministic Soroban unit tests cover:

- authorization and tenant isolation;
- category/scope validation;
- idempotent replay and request conflicts;
- case routing/priority, timer, and escalation lifecycle;
- measure expiry and lift behavior;
- dispute response/resolve/appeal/finalize lifecycle and appeal deadline.

Run:

```sh
cargo test -p career-safety
```

## Rollout / rollback

- Additive new contract; no migration of existing contracts required.
- Rollout: deploy contract, initialize admin, grant tenant roles, integrate
  off-chain services using commitments.
- Rollback: stop issuing new mutations and revoke roles; on-chain records remain
  auditable. Off-chain systems must treat contract as source of state for
  recorded transitions only.

## Dependencies / cross-repo

- Shared CAREER-102..105 work items may be implemented in other ChainVerse
  repositories (API, frontend, ops). This contract provides the on-chain
  authorization/commitment/state primitive only.
