# CAREER-081: Handle interview cancellation and no-shows

**Track:** Interviews | **Component:** on-chain | **Status:** implemented (v1)

Goal: Record actor, reason, notice, attendance evidence, reschedule eligibility, escalation, and fair candidate communication.

## On-chain primitive

`contracts/career-interview-attendance` stores one bounded `Incident` per `(tenant, interview, incident)`: kind (cancellation/no-show), actor and role, neutral reason and escalation codes, commitments to the private explanation, notice evidence and attendance evidence, computed reschedule eligibility, state, decision hash, timestamps and version. At most 32 incidents per interview; records are TTL-extended.

## Lifecycle

`Reported -> Finalized | Expired`. Participants or a coordinator can report; a cancellation must precede the scheduled start, a no-show must follow it. Cancellations with at least 24h notice set `reschedule_eligible = true`. Only a coordinator who did not report the incident may finalize it, with the current version; stale versions and replays are rejected deterministically (`Stale`, `AlreadyExists`), and an identical retry returns the stored version without a second event. Expired reports are finalized by any tenant-scoped reader.

## Privacy boundary

Explanations, identity evidence, accommodations, interview notes and financial documents stay off-chain; only 32-byte commitments and neutral codes reach the ledger. `ATTCAN`, `ATTNOS`, `ATTFIN`, `ATTEXP`, `ATTROLE`, `ATTINIT` carry ids, codes, eligibility and version, never private payloads. Protected attributes are not stored or used for decisions. Authorization is deny-by-default and tenant-scoped; candidate-facing communication and fairness copy are rendered off-chain from the neutral codes.

## Errors

`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `InvalidInput`, `NotFound`, `AlreadyExists`, `InvalidTransition`, `Expired`, `Stale`, `LimitReached`, `TenantMismatch`.

## Dependencies and rollout

Depends on interview booking and the rescheduling primitive (CAREER-080) for the eligibility flag; notifications and escalation workflows consume the events. Ships as a new contract behind a feature flag; rollback is to stop invoking it while existing records remain readable until TTL expiry. Tests cover authorization trees, replay resistance, transitions, no-show timing, expiry, storage bounds/TTL, event schemas, errors and the stable `version()` marker. The matching CAREER-081 communication work lives in the other ChainVerse repositories.
