# CAPSTONE-140: Storage Rent Estimators

## Summary

Provide deterministic, side-effect-free estimates for capstone storage rent planning.

## Module

- `contracts/common/rent_estimator.rs`

## Inputs

- `entries`: number of bounded ledger entries
- `bytes`: bounded serialized byte count
- `ttl_horizon`: requested TTL horizon in ledgers
- `path`: `Read`, `Write`, `Extend`, or `Remove`

## Output

`RentEstimate` reports bounded entries, bounded bytes, TTL horizon, operation units, and total units.

## Assumptions

- Entry base cost is 100 units.
- Byte cost is 8 units per byte.
- TTL contributes 1 unit per 4 ledgers.
- Inputs are clamped to 256 entries and 65,536 bytes to keep estimates bounded.
