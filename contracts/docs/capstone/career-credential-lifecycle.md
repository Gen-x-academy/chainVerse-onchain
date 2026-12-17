# career-credential-lifecycle

Stores only ids, hashes, parties and states. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Attestations (#1550) | `propose_completion`, `confirm_completion` | `cred` |
| Revocation and correction (#1551) | `revoke`, `correct`, `change` | `cred` |
| Sharing (#1552) | `create_presentation`, `view_presentation`, `withdraw_presentation` | none |
| Differential test (#1545) | `recorded_workflow_has_no_drift` | |

## Lifecycle
`Pending` -> `Attested` -> `Revoked`. A correction returns to `Pending`. `Revoked` is terminal.
Every change stores actor, reason hash, time and version. Indexers notify recipients from `cred`.

## Operations
New contract with its own storage: no migration. Rollback is to stop calling it.
On-chain state is public; `view_presentation` scopes the API, it does not hide ledger data.
