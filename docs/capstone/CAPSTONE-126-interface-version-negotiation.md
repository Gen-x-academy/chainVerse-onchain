# CAPSTONE-126: Interface Version Negotiation

## Summary
Provides a bounded on-chain profile for capstone contract interface versions and capability flags so callers can negotiate a supported ABI version before invocation.

## Contract
- `contracts/capstone-interface-negotiation`

## Public API
- `initialize(admin)`
- `set_governor(tenant_id, governor, approved)`
- `publish_interface_profile(tenant_id, governor, service_key, contract_address, min_supported_version, max_supported_version, capability_flags)`
- `negotiate_version(tenant_id, service_key, contract_address, requested_version, required_capability) -> u32`
- `get_profile(...)`

## Behavior
- Governor-authorized profile publication (deny-by-default).
- Rejects unsupported requested versions with deterministic `UnsupportedVersion`.
- Rejects missing required capability with deterministic `IncompatibleVersion`.
- Bounded capability list (`MAX_CAPABILITIES`) and no private payload storage.

## Notes
- Profiles are tenant/service/contract scoped to avoid cross-tenant substitution.
- Clients should call `negotiate_version` before rolling-upgrade invocations and fail closed on error.
