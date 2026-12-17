# capstone-settlement-controls

Stores only ids, hashes, amounts and states. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Partial milestones (#1529) | `configure_milestone`, `accept_tranche`, `dispute_tranche`, `finalize_tranche` | `tranche` |
| Co-funding (#1530) | `create_pool`, `contribute`, `allocate` | none |
| Refund routing (#1531) | `open_escrow`, `set_refund_destination`, `refund` | `refund` |
| Clawback (#1532) | `open_claim`, `answer_claim`, `decide_claim`, `execute_claim` | none |

## Operations
- Deploy, call `initialize`, then `set_operator` for each operator.
- New contract with its own storage: no migration. Rollback is to stop routing calls to it;
  refundable escrow balances must be refunded first.
- Indexers can follow `tranche` and `refund` events and read other state by id.

## Limits
Tranche settlement and pool contributions are accounting records and move no tokens.
