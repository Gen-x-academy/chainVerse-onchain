# CAREER-082: Audit interview fairness and consistency

**Track:** Interviews | **Component:** on-chain | **Status:** implemented (v1)

Goal: Measure stage timing, scoring variance, drop-off, accommodations, and outcomes with suppression thresholds and authorized dimensions.

## On-chain primitive

`contracts/career-interview-fairness` stores one aggregate `Metrics` snapshot per `(tenant, period, report)`: cohort size, stage-seconds total, score sum and sum of squares (enough for variance), drop-offs, accommodation count, and pass/fail/withdraw counts. It also holds a commitment to the detailed off-chain analysis. Only three authorized dimensions are representable: `Overall`, `Stage`, `WorkMode`; protected attributes cannot be encoded. Snapshots are bounded (64 per period) and TTL-extended.

## Lifecycle

`Draft -> Published | Expired`. A tenant-scoped `Analyst` submits; a different tenant-scoped `Auditor` publishes. Suppression thresholds are enforced at both steps: cohorts below 10, and any non-zero outcome/accommodation group below 10, are refused with `Suppressed`. Retries with the same `(tenant, period, report)` and payload return the stored version without a second event; reusing an id for another payload fails with `AlreadyExists`. A stale publish version fails with `Stale`, and publishing after expiry fails with `Expired`.

## Privacy boundary

Interviews, scores by person, accommodation details and analysis narratives stay off-chain; only aggregates and a hash commitment are stored. `FAIRINIT`, `FAIRROLE`, `FAIRSUB`, `FAIRPUB` contain ids, dimension code, cohort size and version, never private payloads. Protected attributes are excluded from ranking and screening by construction: there is no field or dimension for them. Authorization is deny-by-default and tenant-scoped, with separation of duty between analysis and publication.

## Errors

`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `InvalidInput`, `NotFound`, `AlreadyExists`, `InvalidTransition`, `Expired`, `Stale`, `LimitReached`, `TenantMismatch`, `Suppressed`, `SeparationOfDuty`.

## Dependencies and rollout

Depends on the interview lifecycle (CAREER-080/081) for stage timestamps and neutral codes; dashboards consume `FAIRPUB`. Ships as a new contract behind a feature flag; rollback is to stop invoking it while snapshots remain readable until TTL expiry. Tests cover authorization trees, replay resistance, transitions, suppression thresholds, storage bounds/TTL, event schemas, errors and the stable `version()` marker. The matching CAREER-082 dashboard and analysis work lives in the other ChainVerse repositories.
