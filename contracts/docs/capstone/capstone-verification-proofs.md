# capstone-verification-proofs

Stores only ids, salted commitments and states. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Datasets (#1537) | `register_dataset`, `revoke_dataset`, `check_dataset` | none |
| Contributor approvals (#1538) | `propose_statement`, `approve_statement`, `is_fully_approved` | none |
| Embargo (#1539) | `commit_embargo`, `approve_early_release`, `release` | `released` |
| Status lists (#1540) | `publish_status_list`, `status_list` | `statlist` |

## Operations
- Deploy, call `initialize`, then `set_operator` for each operator.
- New contract with its own storage: no migration. Rollback is to stop calling it.
- Use random ids and salted commitments so records cannot be enumerated.
