# CAREER-118: Career Service-Level Objectives

## Goal

Provide an on-chain, privacy-minimized record of Career Launchpad and Talent
Marketplace service-level indicators (SLIs), so that operators can observe
SLO compliance over time without exposing any private participant data.

## Contract

`contracts/career-sli`

## Metrics instrumented

| `SliMetric` variant | Dimension measured |
|---|---|
| `OperationLatency` (1) | End-to-end latency + error rate for general Career API operations |
| `Availability` (2) | Liveness probe: succeeded / failed health ticks |
| `JobIndexDelay` (3) | Age from job-post creation event to search-index visibility |
| `SearchFreshness` (4) | Lag from indexing event to a query returning the posting |
| `NotificationSuccess` (5) | Lag from notification enqueue to provider delivery acknowledgement |
| `CalendarSync` (6) | Lag from calendar-change event to calendar-sync confirmation |
| `VerificationLatency` (7) | Time from credential/document verification request to final outcome |
| `SettlementLatency` (8) | Time from payment-intent open to on-chain settlement finality |

Discriminant values are stable across upgrades; indexers may compare them
numerically.

## Methods

| Method | Auth | Purpose |
|---|---|---|
| `initialize(admin, recorder)` | admin | One-time setup |
| `set_recorder(admin, recorder)` | admin | Rotate the trusted recorder |
| `record_sample(recorder, scope_id, metric, sample_id, started_at, observed_at, succeeded, expected_amount, actual_amount)` | recorder | Submit one SLI observation |
| `get_aggregate(scope_id, metric, day)` | — | Read the daily aggregate |

## Lifecycle and state transitions

```
uninitialized ──initialize──▶ operational
                                   │
                     set_recorder ◀┤
                                   │
                     record_sample─▶ aggregate updated
                                   │
                     get_aggregate─▶ read (no state change)
```

Transitions that are invalid or stale are rejected with stable, actionable
error codes (see §Errors).

## Events

| Topic tuple | Payload | When |
|---|---|---|
| `("SLIUPD", scope_id, metric, day)` | `SliAggregate` | Every successful `record_sample` |
| `("SLIREC",)` | new recorder `Address` | Every successful `set_recorder` |

No PII, no private amounts, no correlation tokens appear in any event.

## Authorization model

Deny-by-default:
- Only the `recorder` address may call `record_sample`.  Any other caller
  receives `NotRecorder` before any state is read.
- Only the `admin` may call `set_recorder`.  Any other caller receives
  `NotAdmin`.
- `require_auth` is called for every mutating operation.
- Tenant boundaries are enforced by `scope_id`: a scope commitment covers one
  logical Career sub-system.  The contract imposes no cross-scope access
  rules, but callers MUST NOT use scopes as correlation handles across tenants.

Protected attributes (candidate identity, employer identity, job-posting
content, interview details, offer terms, accommodations) are excluded by
construction: they never enter the contract.

## Concurrency and replay resistance

Each sample is keyed by `(scope_id, metric, day, sample_id)`.  A second
submission with the same tuple is rejected with `DuplicateSample` regardless
of whether the payload differs.  This prevents duplicate aggregation from
retrying observers without requiring distributed locks.

The `sample_id` is a high-entropy 32-byte commitment supplied by the recorder.
It must not encode PII.

## Privacy boundaries

| Data | Storage location | Rationale |
|---|---|---|
| `scope_id` | On-chain (opaque 32-byte commitment, e.g. `sha256("career-offers")`) | Identifies the sub-system, not a person |
| `sample_id` | On-chain (deduplication sentinel only; boolean value stored) | Prevents duplicates; not linked to any identity |
| Timing fields (`started_at`, `observed_at`) | On-chain (aggregate statistics only) | Individual timestamps are not stored; only sums and maxima |
| `succeeded` / failure counts | On-chain (aggregate counts) | Coarse; not linked to any user |
| Settlement drift amounts | On-chain (aggregate drift sums) | No connection to individual payer or payee |
| Resumes, application answers, identity evidence | Off-chain only | Never submitted to this contract |
| Accommodation requests, interview notes | Off-chain only | Never submitted to this contract |
| Candidate/employer PII | Off-chain only | Never submitted to this contract |
| Private financial documents | Off-chain only | Never submitted to this contract |

No new contract state is appropriate for private content.  Off-chain systems
that produce SLI observations must strip PII before constructing `sample_id`.

## Storage bounds and TTL

| Resource | Bound |
|---|---|
| Per-scope daily sample cap | 50 000 samples / (scope, metric, day) |
| Global daily sample cap | 100 000 samples / day across all scopes |
| Maximum single measurement | 90 days (`7_776_000` seconds) |
| Persistent record TTL (min / max) | ~36 days / ~72 days |
| Instance TTL (min / max) | ~36 days / ~72 days |

TTL is refreshed on every read and write.

## Errors

| Code | Name | Meaning |
|---|---|---|
| 1 | `NotInitialized` | Contract has not been initialized |
| 2 | `AlreadyInitialized` | `initialize` called more than once |
| 3 | `NotAdmin` | Caller is not the admin |
| 4 | `NotRecorder` | Caller is not the authorized recorder |
| 5 | `EmptyReference` | `scope_id` or `sample_id` is the all-zero sentinel |
| 6 | `InvalidTimestamp` | `started_at > observed_at` or `observed_at > now` |
| 7 | `MeasurementTooLong` | Duration exceeds `MAX_MEASUREMENT_SECONDS` |
| 8 | `InvalidAmounts` | Non-zero amounts on a non-settlement metric, or negative amounts on `SettlementLatency` |
| 9 | `DuplicateSample` | Same `(scope_id, metric, day, sample_id)` already recorded |
| 10 | `DailyLimitReached` | Per-scope or global daily cap reached |
| 11 | `Overflow` | Arithmetic overflow in aggregate accumulation |
| 12 | `MetricsNotFound` | No aggregate for the requested `(scope_id, metric, day)` |

Error codes are stable across upgrades; XDR consumers may match numerically.

## Rollout

1. Deploy `career-sli` and call `initialize(governance_multisig, recorder_service)`.
2. Configure the backend SLI collection service with the new contract address
   and the recorder keypair.
3. Backend service emits one `record_sample` call per observed event, using a
   deterministic `sample_id = sha256(event_id || recorder_key)` with PII stripped.
4. Dashboards query `get_aggregate(scope_id, metric, day)` for each scope and
   day of interest.

## Rollback

- Replace the recorder with a no-op address (`set_recorder`) to stop new
  samples.  Existing aggregates remain readable.
- If the contract itself must be replaced, deploy a new instance and
  re-initialize; old aggregates persist until TTL expires.

## Upgrade compatibility

- Error and metric discriminant values are part of the public ABI.  New variants
  must be appended; existing values must not change.
- `SliAggregate` fields may be extended but existing fields must retain their
  types and semantics.
- Tests assert all current discriminant values explicitly to catch accidental
  reordering.

## Accessibility

This contract is a data-recording primitive.  UX accessibility concerns
(WCAG, keyboard navigation, screen-reader support) apply to dashboards and
off-chain tooling that consume `get_aggregate`, not to the contract itself.

## Dependencies

| Dependency | Purpose |
|---|---|
| `soroban-sdk 22.0.11` | Soroban contract runtime |
| Off-chain SLI collection service | Produces `record_sample` calls from Career domain events |
| Career domain contracts (offers, interviews, notifications, settlement) | Source of the timestamps that the recorder observes |

## Corresponding CAREER-118 work in other ChainVerse repositories

The on-chain contract records aggregates only.  The following work lives in
other repositories:

| Repository | Work |
|---|---|
| `chainVerse-backend` | SLI collection service: subscribes to Career events, strips PII, calls `record_sample` |
| `chainVerse-frontend` | SLO dashboard: calls `get_aggregate` and renders trend charts |
| `chainVerse-sdk` | Typed client wrappers and `scope_id` constants (e.g. `sha256("career-offers")`) |

Refer to those repositories' CAREER-118 issues for their specific deliverables.
