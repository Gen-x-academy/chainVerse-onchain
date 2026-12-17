# capstone-finance-integrity

Stores only ids, hashes, amounts and versions. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Fee caps (#1533) | `set_fee_policy`, `accept_intent`, `charge_fee` | `fee` |
| Reconciliation (#1534) | `record_entry`, `verify_complete` | none |
| Dust (#1535) | `split_with_dust` | none |
| Manifests (#1536) | `publish_manifest`, `verify_manifest` | `manifest` |

## Operations
- Deploy, call `initialize`, then `set_operator` for each operator.
- New contract with its own storage: no migration. Rollback is to stop calling it.
- Indexers can follow `fee` and `manifest` events.

## Limits
This contract records and calculates; it moves no tokens. `verify_complete` needs the ordered
entry list from the auditor.
