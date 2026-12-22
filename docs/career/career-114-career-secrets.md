# CAREER-114: Protect Career Secrets and Sensitive Fields

## Goal

Classify and protect provider tokens, contact details, accommodation data,
identity references, private notes, evidence keys, and payout references for
the Career Launchpad and Talent Marketplace.

## Contract

`contracts/career-secrets` → `CareerSecrets`

---

## Privacy model

**Private payloads never enter this contract.**

The caller (an operator service) computes a *commitment* off-chain:

```
commitment = sha256(salt || canonical_field_json)
```

It stores the commitment here, and keeps both the plaintext value and the
salt in an off-chain secret store (e.g. a KMS-backed vault). The contract
stores only:

- the `FieldClass` tag (which class of sensitive data this is),
- the 32-byte commitment,
- version, state, tenant, actor, reason-hash and timestamp metadata.

Nothing that enters a Soroban event or public ledger entry can recover the
original value. The zero hash (`[0u8; 32]`) is explicitly rejected as a
live commitment to prevent accidental no-ops.

Protected attributes (`AccommodationData`, `IdentityReference`, `PrivateNote`)
are never exposed to ranking, screening, or matching logic; the contract
records only commitments and cannot serve plaintext to any caller.

---

## Field classifications

| `FieldClass` | Discriminant | Protects |
|---|---|---|
| `ProviderToken` | 1 | OAuth / API tokens for 3rd-party career service integrations |
| `ContactDetail` | 2 | Candidate or employer email, phone, postal address |
| `AccommodationData` | 3 | Reasonable-accommodation requests and supporting documentation |
| `IdentityReference` | 4 | References to identity documents (passport, national ID, visa) |
| `PrivateNote` | 5 | Internal recruiter / hiring-manager notes about a candidate |
| `EvidenceKey` | 6 | Keys or references to signed evidence files (background check, etc.) |
| `PayoutReference` | 7 | Bank account / wallet / payout routing references |

---

## Methods

| Method | Auth | Purpose |
|---|---|---|
| `initialize(admin)` | admin | One-time setup |
| `set_operator(admin, tenant_id, operator, active)` | admin | Grant/revoke operator per tenant |
| `register(operator, tenant_id, field_id, field_class, commitment, reason_hash, nonce)` | tenant operator | Register a new commitment |
| `rotate(operator, tenant_id, field_id, new_commitment, reason_hash, expected_version, nonce)` | tenant operator | Re-key / re-encrypt a field |
| `void(operator, tenant_id, field_id, reason_hash, expected_version, nonce)` | tenant operator | Permanently invalidate (terminal) |
| `get_commitment(tenant_id, field_id)` | none | Fetch current record |
| `get_audit(tenant_id, field_id, version)` | none | Fetch a specific audit entry |
| `verify(tenant_id, field_id, commitment)` | none | Does a commitment match the latest active one? |
| `next_nonce(operator)` | none | Expected nonce for replay check |
| `is_operator(tenant_id, operator)` | none | Grant check |
| `total_count()` | none | Global commitment count |
| `class_count(tenant_id, field_class)` | none | Per-tenant, per-class count |
| `schema_version()` | none | Installed schema version |

---

## Lifecycle

```
register
   │
   ▼
 Active ──rotate──► Active  (version incremented; audit state = Rotated)
   │
   └──void──► Voided  (terminal; commitment zeroed)
```

- **Active**: commitment is live and passes `verify`.
- **Voided**: permanent; `verify` always returns `false`; no further mutations.
- A `rotate` moves the state *back to Active* at a higher version; the audit
  entry for that version records `Rotated` so the history is complete.
- Stale transitions (wrong `expected_version`) fail with `VersionConflict`.
- Invalid transitions (void→rotate, void→void) fail with `InvalidState`.

---

## Authorization (deny-by-default)

- Nobody holds any role by default.
- **Admin** is set at `initialize`. It is the only account that can call
  `set_operator`. Admin cannot register or rotate commitments (separation of duties).
- **Operator** grants are scoped to a `tenant_id`. An operator of tenant A
  cannot read or modify tenant B's records (the storage key is
  `Commitment(tenant_id, field_id)`).
- Soroban's `require_auth` is called on the operator/admin address before any
  state change.

---

## Replay protection

Every mutating call carries a `nonce: u64`.

- The nonce must equal `next_nonce(operator)` and advances only on success.
- A replayed or out-of-order call fails with `BadNonce` without side effects.
- Validation failures (`ZeroCommitment`, `Unauthorized`) are checked before
  nonce consumption so a failed call does not advance the counter.

---

## Events

| Topic | Payload | Emitted on |
|---|---|---|
| `cs_init` | `(admin, schema_version)` | `initialize` |
| `cs_op` | `(tenant_id, operator, active)` | `set_operator` |
| `cs_reg` | `(tenant_id, field_id, field_class, state, version)` | `register` |
| `cs_rot` | `(tenant_id, field_id, field_class, version)` | `rotate` |
| `cs_void` | `(tenant_id, field_id, field_class, version)` | `void` |

Payloads contain only addresses, opaque identifiers, enum tags and version
numbers. No commitment hash, no plaintext, no reason text enters an event.

---

## Errors

| Code | Name | Meaning |
|---|---|---|
| 1 | `NotInitialized` | `initialize` has not been called |
| 2 | `AlreadyInitialized` | `initialize` called twice |
| 3 | `Unauthorized` | Missing admin or operator grant |
| 4 | `NotFound` | No record for `(tenant_id, field_id)` |
| 5 | `AlreadyExists` | `register` called with an existing `field_id` |
| 6 | `InvalidInput` | Argument out of range (e.g. same commitment on rotate) |
| 7 | `InvalidState` | Transition not allowed from current state |
| 8 | `VersionConflict` | `expected_version` ≠ stored version |
| 9 | `BadNonce` | Nonce mismatch (replay or skip) |
| 10 | `CapExceeded` | Storage cardinality bound reached |
| 11 | `Overflow` | Internal counter overflow |
| 12 | `ZeroCommitment` | Zero hash submitted as a live commitment |
| 13 | `TenantMismatch` | Record belongs to a different tenant |

Error codes are stable: they must not be renumbered across versions.

---

## Storage bounds

| Bound | Limit |
|---|---|
| `MAX_PER_CLASS` | 1 024 commitments per `(tenant_id, field_class)` |
| `MAX_TOTAL` | 50 000 commitments across all tenants |
| `MAX_VERSION` | 1 024 rotations per field before `CapExceeded` |

Persistent keys are extended to `TTL_MIN = 518 400` / `TTL_MAX = 1 036 800`
ledgers (~30–60 days at 5 s/ledger) on every write.

---

## Concurrency guarantees

Soroban's single-writer-per-key model means concurrent `register` calls for
the same `(tenant_id, field_id)` serialize automatically. The first writer
succeeds; the second fails with `AlreadyExists`. `VersionConflict` likewise
prevents lost updates on `rotate` and `void`.

---

## Audit trail

Every state change appends an `AuditEntry` keyed by
`(tenant_id, field_id, version)`:

```rust
pub struct AuditEntry {
    pub actor: Address,        // operator that made the change
    pub reason_hash: BytesN<32>, // sha256(reason_text) — text stays off-chain
    pub time: u64,             // env.ledger().timestamp()
    pub state: CommitmentState, // the new (or recorded) state
    pub version: u32,          // version at which this change occurred
}
```

This satisfies the acceptance criterion: *actor, reason, time, and version
recorded on every state change.*

---

## Upgrade compatibility

`SCHEMA_VERSION = 1` is stored at initialization. A future upgrade that changes
struct layouts must:

1. Bump `SCHEMA_VERSION` in the new WASM.
2. Provide a migration entry-point that reads old records and writes new ones.
3. Keep existing discriminant values unchanged (error codes, field class tags,
   commitment state tags).

---

## Privacy boundaries

| Data | Location | Notes |
|---|---|---|
| Provider token values | Off-chain (KMS vault) | Never enters Soroban |
| Contact details | Off-chain | Only salted hash stored |
| Accommodation request text | Off-chain | Only commitment stored |
| Identity document files | Off-chain | Only reference hash stored |
| Private recruiter notes | Off-chain | Only commitment stored |
| Evidence file content | Off-chain | Only key/reference hash stored |
| Payout routing numbers | Off-chain | Only commitment stored |
| `sha256(salt \|\| value)` commitments | On-chain | Public; value is not recoverable |
| Audit actor addresses + reason hashes | On-chain | No free text |

Resumes, application answers, identity evidence, accommodations, interview
notes, and private financial documents are never placed on the public ledger
or emitted in events.

---

## Accessibility

The contract imposes no restrictions on who may call read-only methods
(`get_commitment`, `verify`, `get_audit`). Write access requires an explicit
operator grant, which must be provisioned by the tenant's onboarding flow
and documented in the operator agreement.

---

## Rollout

1. Deploy `career-secrets` and call `initialize(governance_multisig)`.
2. Grant operator roles via `set_operator` for each active Career tenant.
3. Operator services rotate their existing off-chain secrets and register
   commitments here.
4. Monitor `total_count` and `class_count` to stay within cardinality limits.

## Rollback

- Stop new writes by revoking all operator grants (`set_operator(..., false)`).
- Existing records remain readable until their TTL expires; the off-chain vault
  is the authoritative source of truth.
- A new WASM deployment that bumps `schema_version` can migrate records before
  re-enabling operators.

---

## Dependencies

| Dependency | Contract / System | Notes |
|---|---|---|
| Erasure workflow | `career-erasure` (CAREER-113) | On erasure, call `void` for all fields belonging to the subject |
| Credential lifecycle | `career-credential-lifecycle` (CAREER-130/127) | Evidence key commitments registered here |
| Candidate dashboard | `career-candidate-dashboard` (CAREER-116) | Dashboard sections may reference a contact-detail commitment |
| Data export | `career-data-export` (CAREER-112) | Export omits voided fields; plaintext fetched from vault |

---

## Corresponding CAREER-114 work in other ChainVerse repositories

| Repository | Work item | Notes |
|---|---|---|
| `chainVerse-backend` | CAREER-114 | Implements the off-chain vault, commitment computation, rotation scheduler |
| `chainVerse-frontend` | CAREER-114 | Shows "protected field" badge when a commitment is active; hides field value |
| `chainVerse-indexer` | CAREER-114 | Indexes `cs_reg` / `cs_rot` / `cs_void` events for audit dashboards |

No other on-chain contract is required for CAREER-114: the privacy boundary
is entirely defined by the off-chain vault and this commitment registry.
