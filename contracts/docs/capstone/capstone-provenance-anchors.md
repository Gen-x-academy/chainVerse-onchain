# capstone-provenance-anchors

Stores only ids and hashes. Errors are the `Error` enum (codes 1-12).

| Area | Entry points | Events |
| --- | --- | --- |
| Provenance DAG (#1541) | `add_node` | none |
| Identifier claims (#1542) | `claim_identifier`, `revoke_identifier`, `identifier_claim` | `idclaim` |
| Timestamp batches (#1543) | `anchor_batch`, `verify_inclusion` | `batch` |
| Fuzz harness (#1544) | `fuzz_identifier_claim_invariants` test | |

Merkle nodes are `sha256(xdr(left) || xdr(right))`; pad batches to a power of two.

## Operations
- Deploy, call `initialize`, then `set_operator` for each issuer/operator.
- New contract with its own storage: no migration. Rollback is to stop calling it.
- Reproduce a fuzz failure by narrowing the seed range to the printed seed.
