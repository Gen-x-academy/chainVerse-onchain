# CAPSTONE-133: Domain-Separated Capstone Intents

## Summary
Defines a canonical, domain-separated intent payload hash for capstone signed actions.

## Module
- `contracts/common/intent_domain.rs`

## Domain fields (all bound into hash)
- `network_id`
- `contract_name`
- `function_name`
- `tenant_id`
- `project_id`
- `payload_hash`
- `nonce`
- `expires_at_ledger`

## Canonical encoding
The preimage is `CAPSTONE_INTENT_V1` followed by fixed-width field encodings in the order above. The hash is `sha256(preimage)`.

## Security properties
- Prevents replay across networks, contracts, functions, tenants, and projects.
- Binds payload content and nonce/expiry to the signature domain.
- Uses bounded fixed-size fields only (no private content).

## Usage
Contracts verifying signed intents should construct `SignedIntentDomain`, compute `domain_hash`, and verify signatures against that digest before consuming the nonce.
