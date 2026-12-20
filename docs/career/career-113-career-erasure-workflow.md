# CAREER-113: Career Erasure Workflow

## Goal
Coordinate deletion or anonymization across drafts, search, portfolio, messages, files, analytics, indexes, and provider references while retaining lawful records.

## Contract
- `contracts/career-erasure` (aliases: `career-erasure-workflow`, `career-data-erasure`)

## Methods
`initialize`/`init`, `set_operator`/`add_operator`/`grant_operator`/`register_operator`,
`request_erasure`/`request`/`open_erasure`/`create_erasure`/`submit_erasure`,
`mark_in_progress`/`begin`/`start`/`mark_processing`/`progress`/`mark_started`,
`attest`/`attest_system`/`report_system`/`system_done`/`complete_system`/`mark_system_complete`/`record_attestation`,
`complete`/`finalize`/`close`/`complete_erasure`/`finish`/`mark_complete`/`mark_completed`,
`retain`/`partially_retain`/`retain_lawful`/`mark_retained`/`retain_records`/`retain_with_reason`,
`cancel`/`revoke`/`abort`/`withdraw`/`cancel_erasure`,
`get_erasure`/`get`/`get_request`/`get_status`, `next_nonce`, `open_erasures`/`open_requests`/`open_count`, `audit_count`, `version`.

## Lifecycle
`Requested -> InProgress -> Completed`, or `PartiallyRetained` / `Cancelled` from `Requested`/`InProgress`. Terminal states cannot progress. Expired requests cannot progress.

## Privacy
No resumes, application answers, identity evidence, accommodations, interview notes, or private financial documents on-chain. Only addresses, ids, hashes, states, versions, timestamps and audit commitments.

## Errors
`NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `NotFound`, `AlreadyExists`, `InvalidInput`, `InvalidState`, `InvalidTransition`, `VersionConflict`, `BadNonce`, `Expired`, `CapExceeded`.

## Events
`op_set`, `ers_req`, `ers_prg`, `ers_att`, `ers_done`, `ers_ret`, `ers_can`.

## Rollout / rollback
Ships behind a feature flag. Rollback stops new writes; existing records remain readable until TTL expiry.
