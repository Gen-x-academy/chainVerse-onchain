# career-portfolio

Stores only ids and hashes. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Status lists (#1553) | `publish_status`, `status` | `statlist` |
| Portable export (#1554) | `record_export`, `export` | none |
| Portfolio builder (#1555) | `publish_portfolio`, `portfolio` | `folio` |
| Item visibility (#1556) | `set_visibility`, `can_view` | `visible` |

## Operations
New contract with its own storage: no migration. Rollback is to stop calling it.
Call `initialize`, then `set_operator` for each credential issuer.
Visibility controls what services should serve; ledger data itself is public.
