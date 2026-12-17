# career-interview-kits

Stores only ids, hashes, parties and states. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Interview access (#1565) | `schedule`, `cancel`, `access` | `cancelled` |
| Kits (#1566) | `publish_kit`, `kit` | none |
| Feedback (#1567) | `submit_feedback` | none |
| Accommodations (#1568) | `request_accommodation`, `confirm_accommodation`, `delete_accommodation` | none |

## Operations
New contract with its own storage: no migration. Rollback is to stop calling it.
Encrypt meeting instructions off-chain: ledger data is public, so `access` gates the API only.
Deletion clears current state; ledger history still holds the salted commitment.
