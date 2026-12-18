# Career Stipend Releases (CAREER-095)

Soroban contract for releasing scheduled stipend installments.

## Scope
- Records and executes replay-safe installment releases after time, attendance/milestone condition-hash verification, and challenge-window closure.
- Requires a funding confirmation reference (CAREER-094) and schedule/placement identifiers; stores only IDs/hashes/amounts/state.

## Lifecycle
- `initialize(admin)`.
- Admin grants/revokes tenant roles (`FinanceAdmin`, `Auditor`).
- `schedule_release` registers an eligible release intent (versioned, replay-safe).
- `release_installment` marks release executed once gates pass (time, challenge window, condition hash match).
- `get_release` reads record.

## Authorization & privacy
- Deny-by-default; tenant-scoped role checks.
- No private financial documents or PII in storage/events; events emit IDs, state, version, actor.

## Safety
- Stable errors for auth, missing record, invalid state, time/challenge gates, condition mismatch, replay/version conflicts.
- Replay-safe request IDs prevent duplicate release execution.
- TTL extended on persistent records.

## Dependencies / rollout
- Depends on CAREER-092 schedule terms and CAREER-094 available funding confirmation reference.
- Rollback: revoke roles; unreleased records remain unexecuted.
