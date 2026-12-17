# CAREER-083: Create employment offer drafts

**Track:** Offers | **Component:** on-chain | **Status:** implemented (v1)

Goal: Capture role, employer, candidate, compensation, benefits, location, work mode, start date, conditions, expiry, and authorized signers.

## On-chain primitive

`contracts/career-offer-drafts` stores one bounded `Draft` per `(tenant, offer)`: employer and candidate identifiers, a role code, location/work-mode codes, start date, expiry, a signature threshold, the authorized signer list and collected approvals. Compensation, benefits, conditions and the private rationale are stored only as 32-byte hash commitments (`compensation_hash`, `benefits_hash`, `conditions_hash`, `reason_hash`). Drafts are bounded (64 per tenant) and TTL-extended.

## Lifecycle

`Draft -> Submitted -> Signed`, with `Withdrawn` or `Expired` as terminal exits. The creating employer adds authorized signers, submits when at least one signer is present, and may withdraw before signature. Each signer (with a tenant-scoped `Signer` grant and present in the signer list) may approve once; when approvals reach the threshold the draft becomes `Signed`. Retries with the same payload return the stored version without a second event; reusing an id for a different payload fails with `AlreadyExists`. Stale versions fail with `Stale` and invalid state changes with `InvalidTransition`.

## Privacy boundary

Compensation, benefits, conditions, candidate/application data, identity evidence, accommodations, interview notes and financial documents never enter contract storage, logs or public events. The chain stores only ids, neutral codes, commitments, timestamps, actor, state and version. `OFFINIT`, `OFFROLE`, `OFFNEW`, `OFFSIGNER`, `OFFSUB`, `OFFAPPR`, `OFFSEAL`, `OFFWDR`, `OFFEXP` carry no private payloads. Protected attributes are not stored or used for ranking/screening. Authorization is deny-by-default and tenant-scoped.

## Errors

`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `InvalidInput`, `NotFound`, `AlreadyExists`, `InvalidTransition`, `Expired`, `Stale`, `LimitReached`, `TenantMismatch`, `NotASigner`, `AlreadySigned`.

## Dependencies and rollout

Depends on tenant identity/role provisioning and the interviews/offers product flow; signed drafts feed downstream offer-acceptance and settlement work. Ships as a new contract behind a feature flag; rollback is to stop invoking it while records remain readable until TTL expiry. Tests cover authorization trees, replay resistance, state transitions, expiry, storage bounds/TTL, event schemas, errors and the stable `version()` marker. The matching CAREER-083 draft UI, document storage and notification work lives in the other ChainVerse repositories.
