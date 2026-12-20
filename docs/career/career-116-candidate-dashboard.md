# CAREER-116: Candidate Career Dashboard

## Goal
Let a candidate's dashboard (applications, interviews, offers, credentials, tasks) be **verifiable and shareable** without putting any of its content on-chain.

## Contract
`contracts/career-candidate-dashboard`

| Method | Auth | Purpose |
|---|---|---|
| `publish_section(candidate, section, commitment, item_count, expected_version)` | candidate | Publish/refresh the commitment for one section |
| `grant_view(candidate, viewer, section, expires_at)` | candidate | Time-boxed, per-section view right |
| `revoke_view(candidate, viewer, section)` | candidate | Remove a grant |
| `can_view(candidate, viewer, section)` | none | Check a grant (candidate always true) |
| `verify_section(candidate, section, commitment)` | none | Does an off-chain snapshot match the latest commitment? |
| `get_section(candidate, section)` | none | Commitment, count, version, timestamp |

## Behaviour
- **Commitments only:** a section stores a 32-byte commitment (for example a salted hash of the canonical JSON snapshot), a bare `item_count` (bounded) and a version. No resumes, application answers, interview notes or PII.
- **Versioned and idempotent:** `expected_version` must match the current version (0 for first publish). Re-sending the identical state is a no-op; conflicting writes fail with `VersionConflict`.
- **Consent:** the dashboard service may show a section to a non-owner only while `can_view` is true; grants are per section, expire (max 90 days) and are revocable.
- **Reuse:** other Career contracts (offers, interviews, credentials) keep their own state; the dashboard only commits to the *rendered* off-chain aggregate and does not duplicate it.

## Events
`sec_pub`, `view_grt`, `view_rev`. Payloads are addresses, enums, versions and counts only.

## Errors
`InvalidInput`, `VersionConflict`, `NotFound`, `Overflow`.

## Limits
`MAX_ITEM_COUNT` 100,000; `MAX_GRANT_SECONDS` 90 days; persistent TTL extended on write.

## Cross-repo notes
Backend builds each section snapshot, computes `commitment = sha256(salt || canonical_json)` and keeps the salt; frontend shows a "verified on-chain" badge after `verify_section`; viewers authenticate to the backend and the backend consults `can_view`. Deleting off-chain content is possible; only the opaque commitment remains.
