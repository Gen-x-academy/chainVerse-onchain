# CAREER-121: Canonical Career Contract Registry

## Goal
One on-chain source of truth for **which deployed Career contract instance is canonical**, per scope, so clients, indexers and other contracts never hard-code addresses.

## Contract
`contracts/career-contract-registry`

| Method | Auth | Purpose |
|---|---|---|
| `initialize(admin)` | admin | One-time setup; pins the registry to the network it is deployed on (`env.ledger().network_id()`) |
| `set_governor(admin, scope, governor, active)` | admin | Grant/revoke governance for **one scope only** |
| `register(governor, scope, contract, network_id, abi_version, capabilities, activation_ledger, nonce, expires_ledger)` | scope governor | First canonical instance of a scope |
| `supersede(governor, scope, new_contract, network_id, abi_version, capabilities, activation_ledger, nonce, expires_ledger)` | scope governor | Replace the active instance |
| `retire(governor, scope, contract, nonce, expires_ledger)` | scope governor | Withdraw an instance (terminal) |
| `get_entry`, `get_active`, `resolve`, `history`, `next_nonce`, `is_governor`, `entry_count` | none | Reads |

## Recorded per instance
`scope`, `contract` address, `network_id`, `abi_version`, `capabilities` (bitmask: read, write, events, audit, export, tenancy), `activation_ledger`, `status` (`Active` / `Superseded` / `Retired`), `supersedes`, `superseded_by`, `registered_by`, `registered_ledger`, `intent_hash`.

## Lifecycle and invariants
- **Scoped governance:** a governor of scope A has no authority over scope B. Admin only grants/revokes governors; it cannot register.
- **Network validation:** `network_id` must equal the registry's pinned network; anything else fails with `WrongNetwork`.
- **ABI / capabilities:** `abi_version >= 1`; capabilities must be non-empty and only known bits. `supersede` requires a **strictly higher ABI version** and **no capability loss**, and may not activate before the instance it replaces.
- **Activation:** `activation_ledger` must be between now and `MAX_ACTIVATION_DELAY` (~30 days). `resolve(scope)` returns the new instance only from its activation ledger on, and the superseded one until then.
- **Superseding:** the old entry becomes `Superseded` with `superseded_by` set; it can never be registered or activated again (`AlreadyRegistered`). `Retired` is terminal; retiring the active instance leaves the scope without a canonical one until a new `register`.
- **Bounds:** at most 32 instances per scope (`MAX_HISTORY_PER_SCOPE`) and 2,000 entries overall; persistent/instance TTL is extended on every write.

## Replay protection
Each mutation is an intent that is:
- **domain separated:** hash over a fixed domain tag, the registry address, the network id, the action, scope, governor, target, ABI, capabilities, activation ledger, nonce and expiry (the hash is stored on the entry and emitted in the event for off-chain audit);
- **ordered:** the per-governor `nonce` must equal `next_nonce(governor)` and advances only on success (replayed or skipped nonces fail with `BadNonce`);
- **bounded:** `expires_ledger` must be in the future and at most `MAX_INTENT_WINDOW` (~1 day) ahead.
Soroban `require_auth` additionally binds the signature to all arguments.

## Events
`gov_set`, `reg_new`, `reg_sup`, `reg_ret`.

## Errors
`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `NotFound`, `AlreadyRegistered`, `InvalidInput`, `InvalidState`, `WrongNetwork`, `BadNonce`, `IntentExpired`, `ActiveExists`, `CapExceeded`.

## Privacy
Only addresses, identifiers, version numbers and capability bits. No candidate, employer or document data.

## Rollout / rollback
- Roll out: deploy, `initialize` with a governance multisig as admin, grant per-scope governors, register the current Career contracts.
- Rollback of a bad release: `supersede` to a fixed instance, or `retire` (clients then see no canonical instance and must fail closed).
- Cross-repo: backend, indexer and SDK should resolve addresses with `resolve(scope)` and treat `Superseded`/`Retired` as non-canonical. Scope ids are 32-byte identifiers (for example `sha256("career-offers")`) published in the SDK.
