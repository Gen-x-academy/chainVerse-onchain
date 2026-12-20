# CAREER-117: Employer Hiring Dashboard

## Goal
Commit to and control access to employer hiring dashboard views (pipeline, stage conversion, offer activity, time to hire) with **tenant isolation**, **fairness review** and an **audit trail**, without publishing any candidate-level or private payloads.

## Contract
`contracts/career-employer-dashboard`

| Method | Auth | Purpose |
|---|---|---|
| `initialize(admin)`, `set_tenant_admin(admin, tenant, account, active)` | platform admin | Designate tenant administrators |
| `set_member(tenant_admin, tenant, member, role)` | tenant admin | Assign `Recruiter`, `Viewer`, `Auditor`, or remove (`None`) |
| `publish_view(recruiter, tenant, view_id, kind, metrics_hash, cohort_size, expected_version)` | Recruiter | Commit to a view |
| `review_fairness(auditor, tenant, view_id, outcome, review_hash, expected_version)` | Auditor | Clear or flag the current version |
| `open_view(viewer, tenant, view_id)` | tenant member | **Audited** read access |
| `verify_view(tenant, view_id, metrics_hash)` | none | Presented view matches the committed, cleared one |
| `get_role`, `audit_count`, `audit_head` | none | Reads |

## Controls
- **Tenant boundaries:** every key includes the tenant id and roles are per tenant. A role (or tenant admin) in tenant A has no authority in tenant B; the platform admin only designates tenant admins and cannot read or publish views.
- **Roles:** Recruiters publish; Viewers read only fairness-**Cleared** views; Auditors review and read everything in the tenant. Removing a member takes effect immediately.
- **Fairness hook:** a new or changed view is `Pending`. An Auditor **other than the publisher** (`SeparationOfDuty`) sets `Cleared` or `Flagged` with a commitment to the review. Republishing resets the review. `verify_view` is true only for a cleared view with matching commitment.
- **Small-cell suppression:** `cohort_size` must be at least 5 (`MIN_COHORT`) so views cannot single out candidates.
- **Audit:** publishes, reviews and opens extend a per-tenant hash chain (`audit_head`); events carry the new head.
- **Idempotency:** identical re-publish/re-review at the same version is a no-op; stale versions fail with `VersionConflict`.
- **Bounds:** 5,000 views per tenant; TTL extended on writes.

## Privacy
Only commitments, enums, cohort sizes, addresses and versions. No candidate names, notes, demographics, scores or free text. Fairness analysis itself (metrics, protected-attribute breakdowns) is computed off-chain; only the review outcome commitment is recorded.

## Events / errors
Events: `tadm_set`, `mem_set`, `view_pub`, `fair_rev`, `view_opn`. Errors: `NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `NotFound`, `InvalidInput`, `InvalidState`, `VersionConflict`, `CapExceeded`, `FairnessPending`, `SeparationOfDuty`.

## Cross-repo notes
Backend renders the dashboard, hashes the canonical aggregate and calls `publish_view`; the fairness service reviews and calls `review_fairness`; the UI calls `open_view` through the backend so each access is on the audit chain. Tenant ids are shared identifiers also used by the offer and interview Career contracts.
