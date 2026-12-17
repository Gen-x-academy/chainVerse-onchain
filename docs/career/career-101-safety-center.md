# CAREER-101: Career Marketplace Safety Center (On-chain)

## Goal
Provide a privacy-minimized on-chain safety center primitive for reporting, blocking, case status, and trusted-support actions.

## Contract
- `contracts/career-safety-center`
- Methods: `initialize`, `set_operator`, `submit_case`, `update_case`, `set_block`, `get_case`, `is_blocked`

## Functional mapping
- **Reporting / scam / abuse / emergency / privacy cases**: `submit_case` records a tenant-scoped case commitment (category + evidence/privacy hashes) with `Open` status.
- **Trusted support / case status**: admin-authorized operators update case status with action-hash commitments through a versioned transition machine.
- **Blocking / privacy choices**: `set_block` stores reporter-controlled block flags keyed by subject commitment hash; no raw identity on-chain.
- **Scam guidance / emergency advice content**: kept off-chain; on-chain `action_hash` references the guidance/advice artifact served by trusted support.

## Lifecycle / Invariants
- Case statuses: `Open -> UnderReview/Escalated/Closed`, `UnderReview -> Escalated/Resolved/Closed`, `Escalated -> UnderReview/Resolved/Closed`, `Resolved -> Closed`.
- Stale/invalid transitions fail with stable errors (`VersionConflict`, `InvalidState`).
- Duplicate case submission is idempotent for identical payload; conflicting duplicate IDs are rejected.
- Authorization is deny-by-default: reporter auth required for submission/blocking; operator role required for case updates.

## Privacy
- No resumes, application answers, identity evidence, accommodations, interview notes, private financial documents, or raw report text on-chain.
- Only hashes, IDs, enums, actor addresses, versions, and timestamps are stored/emitted.

## Dependencies / Cross-repo
- Off-chain support systems hold report content, guidance, emergency playbooks, and identity/notification workflows.
- Corresponding CAREER-101 work in other ChainVerse repositories should reference case IDs/action hashes for UI/support workflows.

## Rollout / Rollback
- Rollout: deploy, initialize admin, grant trusted-support operators, route reports to create on-chain case commitments.
- Rollback: revoke operators to freeze status updates; retain case/block records for audit.

## Security / Limits
- Tenant-scoped case keys and bounded case count (`MAX_CASES`).
- Persistent TTL extended on writes/reads.
- Events emitted for operator changes, case creation/updates, and block changes.
