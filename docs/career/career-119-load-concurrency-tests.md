# CAREER-119: Career Load and Concurrency Tests

## Goal
Exercise discovery, applications, interview booking, decisions, offer acceptance, credential verification, and settlement under realistic contention.

## Delivery
`contracts/career-e2e` is a test-only crate. It ships no contract and adds no contract state. This is appropriate because CAREER-119 verifies existing primitives rather than introducing a new lifecycle transition.

The harness registers these existing contracts on one simulated ledger:
- `career-candidate-dashboard` — discovery commitments and time-boxed view grants.
- `career-workflow-coordinator` — idempotent lifecycle/application anchor.
- `career-engagement-scheduling` — interview booking and confirmation.
- `career-offer-drafts` — offer decisions and multi-signer sealing.
- `career-interview-rescheduling` — reschedule decisions, stale-version and expiry guards.
- `career-offer-acceptance-intent` — offer acceptance with nonce and request replay protection.
- `career-credential-lifecycle` — completion attestation, revocation, correction, and scoped presentation sharing.
- `career-stipend-releases` — settlement installments with version, request markers, and challenge window.

## Concurrency model
Soroban executes one contract call at a time per transaction. The tests model contention with:
- duplicate client retries that resend the same request id and payload;
- two callers that read the same record version before either commits;
- competing callers for one interview window or one open reschedule proposal;
- bursts that fill bounded storage.

Every path asserts that one caller wins, stale versions fail with a stable error, retries are idempotent, and retried calls emit no duplicate event.

## Tests
- `tests/load.rs` — burst tests for discovery, applications, interview booking, decisions, offer acceptance, credential verification, settlement, and a full lifecycle.
- `tests/concurrency.rs` — authorization trees, tenant scope, replay resistance, stale/invalid transitions, expiry, storage bounds, event silence on retries, stable error codes, TTL liveness, version markers, and a resource-budget check.

All tests are deterministic: fixed seeds, fixed ledger timestamps, no wall-clock or randomness.

## Privacy boundaries
No resumes, application answers, identity evidence, accommodations, interview notes, or private financial documents are stored by this harness. Existing contracts store only IDs, addresses, hashes, enums, versions, and timestamps. Application payloads and private offer/credential content remain off-chain; there is no dedicated on-chain job-application contract on main, so the test anchors application creation to the workflow coordinator's idempotent workflow record.

## Dependencies and cross-repo work
- Depends on the Career contracts listed above and the Soroban test host.
- Corresponding CAREER-119 work in other ChainVerse repositories covers off-chain application storage, UI load, indexer backlog, notification deduplication, and end-to-end tests against deployed contracts.

## Accessibility
This change is test-only and adds no user interface. Existing accessibility gates stay in the contracts under test and are not changed.

## Rollout and rollback
- Rollout: run `cargo test -p career-e2e` in CI with the existing workspace.
- Rollback: remove the test crate from the workspace and CI; no on-chain state or contract ABI changes are involved.
- Upgrade compatibility: version markers for `career-offer-drafts`, `career-interview-rescheduling`, and `career-workflow-coordinator` remain asserted at `1`.
