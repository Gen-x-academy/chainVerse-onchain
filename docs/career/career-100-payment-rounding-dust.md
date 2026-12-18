# CAREER-100: Payment Rounding and Dust Handling (On-chain)

## Goal
Provide a deterministic on-chain primitive for per-asset rounding policy and dust disposition.

## Contract
- `contracts/career-payment-rounding`
- Methods: `initialize`, `set_operator`, `set_policy`, `quote_allocation`, `record_dust_disposition`, `get_policy`

## Behavior
- Policy defines `decimals`, `min_transfer`, and terminal `dust_disposition` (`CarryForward`, `Treasury`, `RefundPayer`) plus a recipient commitment hash.
- Allocation is deterministic: `per_unit = total / units`, `distributed = per_unit * units`, `dust = total - distributed`.
- Per-unit amounts below `min_transfer` are rejected; zero-unit allocations with non-zero total are rejected to prevent locked value.
- Dust dispositions are recorded by `disposition_id` and are idempotent for identical payloads.

## Privacy
- No private financial documents or identities on-chain; only aggregate amounts, IDs, hashes, and actor addresses.

## Dependencies / Cross-repo
- Off-chain payment execution applies the recorded disposition to actual transfers.
- Corresponding CAREER-100 work in other ChainVerse repositories should reference the same policy/version and disposition IDs.

## Rollout / Rollback
- Rollout: set per-asset policy, use `quote_allocation` in shadow mode, then require `record_dust_disposition` before settlement.
- Rollback: revoke operators; retain policy/disposition records for audit.

## Security / Limits
- Deny-by-default operator authorization.
- Versioned policy updates (`VersionConflict` on stale writes).
- Checked arithmetic for distribution.
