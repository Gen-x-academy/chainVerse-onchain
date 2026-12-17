# CAREER-098: Career Financial Ledger Reconciliation (On-chain)

## Goal
Provide a privacy-minimized on-chain reconciliation record primitive for career financial ledgers.

## Contract
- `contracts/career-financial-reconciliation`
- Methods: `initialize`, `set_operator`, `open_run`, `resolve_run`, `get_run`
- State: tenant-scoped reconciliation runs keyed by `(tenant_id, run_id)` with ledger/external hash commitments, status, version, actor, and timestamps.

## Lifecycle / Invariants
- Status transitions: `Open -> Matched | Mismatch`, `Mismatch -> Mismatch (resumable update) | Resolved`.
- Stale or invalid transitions fail with stable errors (`VersionConflict`, `InvalidState`, `AlreadyExists`).
- Replay/idempotency: identical `open_run` payload returns existing record; identical mismatch report is a no-op.
- Authorization is deny-by-default: only admin-authorized operators may mutate records; admin required for role changes.
- Tenant boundary is enforced by keying all records by `tenant_id`.

## Privacy
- No resumes, application answers, identity evidence, accommodations, interview notes, or private financial documents on-chain.
- Only hashes/IDs/status metadata and actor addresses are stored/emitted.

## Dependencies / Cross-repo
- Off-chain systems (other ChainVerse services/repos) own detailed intents, holds, releases, refunds, fees, bounties, and external transaction rows; this contract stores reconciliation commitments/status only.
- Corresponding CAREER-098 work in other ChainVerse repositories should publish/compare the same run hashes.

## Rollout / Rollback
- Rollout: deploy contract, initialize admin, grant operator roles, start with shadow reconciliation runs.
- Rollback: revoke operator roles to freeze writes; retain records for audit; off-chain ledger remains source of detailed entries.

## Security / Limits
- Bounded run count per tenant (`MAX_RUNS`).
- Persistent TTL extended on writes/reads.
- Events emitted for role changes and run lifecycle.
