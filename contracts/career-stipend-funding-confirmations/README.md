# Career Stipend Funding Confirmations (CAREER-094)

Soroban contract for confirming stipend escrow funding finality.

## Scope
- Reconciles funding confirmation against intent/placement references: asset, destination commitment, expected amount, confirmed amount, finality reference hash.
- Marks funding as `Available`, `Underpaid`, `Overpaid`, or `Rejected` with actor/reason/time/version recorded.
- Stores no private financial documents; only IDs, hashes, amounts, and state.

## Lifecycle
- `initialize(admin)`.
- Admin grants/revokes tenant roles (`FinanceAdmin`, `Auditor`).
- `confirm_funding` records a replay-safe confirmation decision.
- `get_confirmation` reads the record.

## Authorization & privacy
- Deny-by-default; tenant-scoped role checks.
- No PII/private payloads in events; events emit IDs, state, version, actor only.

## Safety
- Stable errors for auth, missing record, invalid amounts, stale version, replay conflict, invalid state.
- Replay-safe `request_id` prevents duplicate confirmations.
- TTL extended on persistent records.

## Dependencies / rollout
- Depends on CAREER-093 funding intent (intent_id/reference carried).
- CAREER-095 release checks confirmation is `Available`.
- Rollback: revoke roles; confirmation records are immutable decisions keyed by request.
