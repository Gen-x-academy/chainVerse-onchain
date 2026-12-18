# Career Stipend Schedules (CAREER-092)

Soroban contract for configuring privacy-minimized internship stipend schedules.

## Scope
- Defines schedule terms as on-chain commitments: amount, asset, payer, recipient commitment, cadence, milestone/attendance condition hashes, fee bps, start/end, and accepted policy version.
- Stores only IDs, addresses, hashes, numeric terms, and state. No resumes, application answers, identity evidence, accommodations, interview notes, or private financial documents.

## Lifecycle
- `initialize(admin)` once.
- Admin grants/revokes tenant-scoped roles (`PayerAdmin`, `Auditor`).
- `configure_schedule` creates a versioned schedule (replay-safe via `request_id`).
- `update_schedule` updates mutable terms before activation with version check + replay-safe `request_id`.
- `cancel_schedule` cancels a non-released schedule with reason hash and version check.

## Authorization & privacy
- Deny-by-default; every mutating action requires authenticated role.
- Tenant boundary is part of every key; cross-tenant access is impossible by keying and explicit checks.
- No PII in storage or events; events contain only tenant/schedule IDs, actor, state, version, and reason hash.

## Errors / safety
- Stable `ContractError` codes for auth, tenant/state/version conflicts, invalid terms, and replay conflicts.
- Request markers prevent duplicate/replayed mutations.
- Persistent entries extend TTL on write/read.

## Rollout / dependencies
- Upstream dependency for CAREER-093..095 funding/release contracts: schedule must exist and be `Active`/configured.
- Rollback: stop granting roles and cancel unused schedules; contract state is append-only by request marker.
