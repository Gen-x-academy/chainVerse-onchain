# CAREER-122: Cross-Contract Career Workflow Coordinator

## Goal
Coordinate credential, offer, placement, escrow, stipend, dispute, and revocation transitions with explicit workflow IDs and compensating states.

## Contract
- `contracts/career-workflow-coordinator` (aliases: `career-workflow`, `career-coordinator`)
- Methods: `initialize`/`init`, `create_workflow`/`start_workflow`/`create`/`start`, `advance`/`advance_workflow`/`transition`/`move_to`, `complete`/`complete_workflow`/`finalize`, `fail`, `compensate`/`compensate_workflow`/`rollback`, `retry`/`retry_workflow`, `get_workflow`/`get`/`get_state`, `is_complete`/`is_completed`, `version`.

## Workflow fields
- workflow_id, subject_id, status, step, compensating, retries, version, created_at, updated_at.

## Lifecycle / Invariants
- States: Pending -> Active -> Completed | Failed | Compensated.
- Steps: Init -> Credential -> Offer -> Placement -> Escrow -> Stipend -> Dispute -> Revocation -> Done.
- Partial execution is recoverable: repeated advance calls with the same expected/next step converge.
- Duplicate creation with the same workflow ID and subject converges.
- Retries increment a counter and reactivate the workflow.

## Privacy
- Stores only workflow IDs, subject IDs, states, steps, counters, timestamps, and versions.
- No resumes, answers, identities, interview content, accommodations, or private terms on-chain.

## Security / Limits
- Admin-only mutations with `require_auth`.
- Bounded TTL via persistent storage extension.
- Deny-by-default for unknown workflows.
