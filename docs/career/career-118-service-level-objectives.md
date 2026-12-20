# CAREER-118: Career Service-Level Objectives

## Goal
Instrument latency, availability, job delay, search freshness, notification success, calendar sync, verification, and settlement indicators for the Career Launchpad and Talent Marketplace.

## Contract
`contracts/career-sli` is a new, privacy-minimized Soroban contract.

| Method | Auth | Purpose |
|---|---|---|
| `initialize(admin)`, `version()` | admin | Set governance admin and expose ABI version `1` |
| `set_recorder(admin, tenant, recorder, active)` | admin | Grant or revoke a tenant-scoped recorder |
| `is_recorder(tenant, account)` | read | Check recorder grant |
| `set_objective(actor, tenant, metric, input)` | admin | Create or update an objective with optimistic versioning |
| `record_sample(recorder, tenant, metric, sample_id, started_at, observed_at, succeeded)` | recorder | Record one indicator sample into a daily aggregate |
| `get_objective(tenant, metric)` | read | Read objective, actor, reason, time, and version |
| `get_aggregate(tenant, metric, day)` | read | Read daily aggregate |
| `evaluate(tenant, metric, day)` | read | Compare the daily aggregate with the active objective |

## Indicators
`Latency`, `Availability`, `JobDelay`, `SearchFreshness`, `NotificationSuccess`, `CalendarSync`, `Verification`, `Settlement`.

## Lifecycle and invariants
- Objectives are keyed by `(tenant, metric)`. Version starts at `1` and grows by one per accepted update.
- A stale `expected_version` fails with `Stale`. An identical retry of the last accepted update returns the stored version and emits no new event.
- Timestamps must satisfy `started_at <= observed_at <= ledger time`, and duration must not exceed `MAX_DURATION_SECONDS` (90 days).
- Aggregate counts, totals, and versions are checked for overflow. Failures increment `failure_count`; successes increment `success_count`.
- `evaluate` reports `expired` when `expires_at` has passed and `met` only when the objective is not expired, duration is within the limit, and success rate meets `min_success_bps`.
- Daily tenant sample cap is `MAX_SAMPLES_PER_DAY` (10,000). Sample IDs deduplicate within a tenant, metric, and UTC day.

## Errors
`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `EmptyReference`, `InvalidTimestamp`, `MeasurementTooLong`, `DuplicateSample`, `DailyLimitReached`, `InvalidObjective`, `Stale`, `NotFound`, `Expired`, `Overflow`.

## Privacy
Only tenant IDs, metric enum, UTC day, duration/count totals, actor addresses, reason hashes, and versions are stored or emitted. Protected attributes and private payloads (resumes, application answers, identity evidence, accommodations, interview notes, private financial documents, notification bodies, calendar event details) never enter the contract, events, or logs.

## Events
- `SLIINIT(admin, version)`
- `SLIROLE(tenant, recorder, active)`
- `SLIOBJ(tenant, metric)` with `(actor, version, time)`
- `SLIUPD(tenant, metric, day)` with `(version, succeeded, recorder)`

## Dependencies and cross-repo work
- Off-chain recorders in other ChainVerse repositories measure latency, availability, job delay, search freshness, notification success, calendar sync, verification, and settlement from their own systems and submit bounded samples.
- Tenant administration and recorder key custody live off-chain.
- Corresponding CAREER-118 work in other ChainVerse repositories includes dashboards, alerting, and provider-side notification and calendar sync instrumentation.

## Accessibility
This change adds no UI. Off-chain dashboards that present these indicators should follow the ChainVerse accessibility guidance for contrast, keyboard access, and readable labels.

## Rollout and rollback
- Rollout: deploy contract, initialize admin, grant recorder roles per tenant, then publish objectives and start with shadow samples.
- Rollback: revoke recorder roles to freeze writes, or stop submitting samples. Records remain readable until TTL expiry. No migration of private content is required.
- Upgrade compatibility: ABI version marker is `1`; new metrics and errors are additive.
