# CAREER-080: Handle interview rescheduling

**Track:** Interviews | **Component:** on-chain | **Status:** implemented (v1)

Goal: Apply notice policy, participant approval, conflict recheck, access rotation, calendar updates, reasons, and retry-safe notifications.

## On-chain primitive

`contracts/career-interview-rescheduling` is the only new contract. It stores a bounded, TTL-extended `Reschedule` record per `(tenant, interview, proposal)`: the new UTC start, a neutral reason code, hash commitments to the private explanation, the off-chain conflict recheck, the access rotation and the calendar update, the approval state, actor, reason code, timestamps and version. At most one proposal is open per interview and at most 16 changes can be applied.

## Lifecycle

`Proposed -> Applied | Declined | Expired`. The proposer must hold an active, unexpired `Candidate`, `Interviewer` or `Coordinator` grant for that exact tenant; only a different scoped participant (or coordinator) may approve or decline. Approvals require the current version; a stale version fails with `Stale`. Proposals need 24h notice, an approval window between now and the new start capped at 30 days, and expire automatically. Replaying the same proposal/approval/decline id and payload returns the stored version without a second event; reusing an id for a different payload fails with `AlreadyExists`.

## Privacy boundary

Private explanations, accommodation details, interview notes, calendar event bodies, access credentials and notification delivery remain off-chain. The chain holds only 32-byte commitments and neutral codes. Events (`RSPROP`, `RSCHED`, `RSDECL`, `RSEXP`, `RSROLE`, `RSINIT`) contain ids, reason codes, the UTC start and version; they never contain private payloads. Protected attributes are not dimensions of any scoring or screening calculation here. Authorization is deny-by-default and tenant-scoped.

## Errors

`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `InvalidInput`, `NotFound`, `AlreadyExists`, `InvalidTransition`, `Expired`, `Stale`, `LimitReached`, `TenantMismatch`.

## Dependencies and rollout

Depends on interview booking/identity in the app and on the tenant role provider; the settlement and notification work consume `RSCHED`. Ships as a new contract behind a feature flag; rollback is to stop calling it while existing records remain readable until TTL expiry, with no changes to other contracts. Tests cover authorization trees, replay, transitions, expiry, storage bounds/TTL, event topic schemas, errors and the stable `version()` compatibility marker. The matching CAREER-080 UI/calendar/notification work lives in the other ChainVerse repositories.
