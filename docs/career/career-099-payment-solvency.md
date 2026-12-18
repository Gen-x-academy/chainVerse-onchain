# CAREER-099: Career Payment Solvency Enforcement (On-chain)

## Goal
Provide a privacy-minimized on-chain solvency invariant primitive for career payment accounting.

## Contract
- `contracts/career-payment-solvency`
- Methods: `initialize`, `set_operator`, `apply_mutation`, `get_ledger`
- State: per-tenant/per-asset aggregate ledger (`held`, `pending_release`, `pending_refund`, `fees_reserved`, `available`, version, actor, time).

## Invariant / Lifecycle
- Every mutation enforces: `held == pending_release + pending_refund + fees_reserved + available` and no bucket below zero.
- Violations fail with stable errors (`Insolvent`, `AmountInvalid`, `Overflow`).
- Version conflict rejects stale/replayed writes (`VersionConflict`); `action_id` provides idempotent replay safety for duplicate submissions.
- Authorization is deny-by-default (admin-granted operators only).

## Privacy
- Stores aggregate numeric balances only; no private financial documents, identity evidence, or application data on-chain or in events.

## Dependencies / Cross-repo
- Off-chain payment services compute intent-level details and submit aggregate mutations.
- Corresponding CAREER-099 work in other ChainVerse repositories should use the same asset/action identifiers when emitting reconciliation feeds.

## Rollout / Rollback
- Rollout: initialize, register operators, seed opening balances from audited off-chain snapshot, then apply mutations.
- Rollback: revoke operators to freeze mutations; reconcile off-chain ledger from last on-chain version.

## Security / Limits
- Checked arithmetic prevents overflow.
- Tenant/asset keyed storage boundaries.
- Persistent TTL extended on writes/replays.
