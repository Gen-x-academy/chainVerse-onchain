# CAPSTONE-151: Capstone Deployment Manifests

## Summary

Publish a versioned deployment manifest schema for capstone releases.

## Files

- `docs/capstone/capstone-deployment-manifest.schema.json`
- `docs/capstone/CAPSTONE-151-deployment-manifests.md`

## Required fields

- `manifest_version`
- `network_passphrase`
- `activation_ledger`
- `contracts`

## Contract entries

Each contract entry includes `service_key`, `contract_id`, `wasm_hash`, `abi_version`, and `admin`. Optional `dependencies` list service keys that must be present in the same manifest.

## Validation rules

- All contracts must target the single `network_passphrase` declared at the manifest level.
- `wasm_hash` must be a 64-character hexadecimal digest.
- Versions and activation ledgers must be positive integers.
- Tooling verifies the manifest signature and code hashes before activation.

## Notes

Manifests are append-only release artifacts. Later manifests supersede earlier service entries only by declaring a new `abi_version` or `wasm_hash` with a later activation ledger.
