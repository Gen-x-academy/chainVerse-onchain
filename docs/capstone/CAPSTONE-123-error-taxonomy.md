# Capstone Error Taxonomy

This document defines the shared error-code ranges for capstone contracts on `main`.
It supports deterministic client handling and collision-free workspace integration.

## Namespaces

| Range | Domain | Meaning |
|---|---:|---|
| 1-19 | Common lifecycle | initialization, missing state, duplicate setup |
| 20-39 | Authorization | missing auth, role denial, tenant mismatch, invalid signer |
| 40-59 | State and versioning | invalid state, version conflict, superseded record |
| 60-79 | Validation and bounds | invalid input, hash mismatch, capacity exceeded, overflow |
| 80-99 | Time and expiry | expired intent, not-yet-active grant, deadline exceeded |
| 100-119 | Funds and settlement | insufficient funds, asset mismatch, reconciliation failure |
| 120-139 | Dependency and integration | missing dependency, incompatible interface, manifest mismatch |

## Rules

- Contract-specific errors MUST map into these domains.
- Existing numeric codes remain stable; new codes are appended, never repurposed.
- Clients SHOULD treat unknown codes as non-retryable unless the contract documents otherwise.
- Error names are stable ABI surface; renaming requires a major interface-version bump.

## Standard mappings

- `Unauthorized` / `NotAuthorized` -> 20
- `WrongTenant` / `TenantMismatch` -> 21
- `InvalidState` / `NotActive` -> 40
- `VersionConflict` / `IncompatibleVersion` -> 41
- `InvalidAmount` / `InvalidInput` / `HashMismatch` -> 60
- `CapacityExceeded` / `Overflow` -> 61
- `Expired` / `InvalidExpiry` -> 80
- `InsufficientFunds` / `AssetMismatch` -> 100
- `DependencyMissing` / `DependencyIncompatible` -> 120
