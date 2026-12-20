# CAREER-107: Detect Fraudulent Career Activity (On-chain)

## Goal
Provide a privacy-minimized on-chain fraud-signal primitive for the Career marketplace. Flag coordinated scams, fake employers, credential abuse, payment manipulation, account takeover, and mass outreach for human review.

## Contract
- `contracts/career-fraud-signals` (aliases: `career-fraud-detection`, `career-fraud`)
- Methods: `init`, `raise_signal`, `update_signal`, `resolve_signal`, `file_appeal`, `get_signal_summary`, `get_signal_full`, `paused`, `pause`, `unpause`, `set_detector`, `set_reviewer`, `upgrade`

## Functional mapping
- Detector raises advisory signals in `Flagged` state; no automatic rejection or enforcement.
- Categories cover career-specific fraud patterns: coordinated scams, fake employers, credential abuse, payment manipulation, account takeover, mass outreach, plus generic duplicates/document reuse/manipulated evidence/coordinated submissions.
- Human reviewer resolves signals; full appeal lifecycle supported.
- Summary omits evidence references and reviewer notes to limit exposure.

## Lifecycle / Invariants
- Statuses: `Flagged -> Confirmed | Dismissed | UnderAppeal -> AppealUpheld | AppealRejected`.
- Terminal states cannot be overwritten.
- `risk_score` advisory in 0-100.
- Idempotent raise for identical payload; conflicting duplicates rejected.
- Authorization deny-by-default: detector raises/updates, reviewer resolves, admin manages roles/pause/appeals.

## Privacy
- No resumes, application answers, identity evidence, accommodations, interview notes, or private financial documents on-chain.
- Only opaque application IDs, bounded descriptions/evidence references, categories, scores, actors, timestamps, versions.

## Dependencies / Cross-repo
- Off-chain detection services supply signals and evidence bundles; contract stores commitments/references only.
- Corresponding CAREER-107 work in other ChainVerse repositories should reference signal IDs and statuses.

## Rollout / Rollback
- Rollout: deploy, init admin/detector/reviewer, integrate detectors.
- Rollback: pause or rotate detector/reviewer; retain records for audit.

## Security / Limits
- Bounded field sizes and TTL extension.
- Paused gate blocks mutations; reads remain available.
- Tenant/project boundaries enforced by off-chain orchestration; on-chain records keyed by opaque application ID.
