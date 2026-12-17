# career-showcase-review

Stores only ids, hashes and states. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Showcase items (#1557) | `add_item`, `verify_item`, `item` | `verified` |
| Resume versions (#1558) | `publish_resume`, `resume` | none |
| Review requests (#1559) | `request_review`, `comment_review`, `resolve_review` | none |
| Accessibility gate (#1560) | `record_accessibility`, `publishable` | none |

Accessibility mask bits: 1 alternatives, 2 contrast, 4 headings, 8 keyboard, 16 transcript,
32 documents, 64 motion.

## Operations
New contract with its own storage: no migration. Rollback is to stop calling it.
Call `initialize`, then `set_operator` for verifiers and checkers.
