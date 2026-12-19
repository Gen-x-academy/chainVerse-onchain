# CAREER-112: Authenticated Career Data Export

## Goal
Authenticated, auditable export of a candidate's career data with **no data on-chain**: the file is produced and delivered off-chain; the chain holds the authorization, commitments and an audit trail.

## Contract
`contracts/career-data-export`

| Method | Auth | Purpose |
|---|---|---|
| `initialize(admin)`, `set_operator(admin, operator, active)` | admin | Registers the export-service operator accounts |
| `request_export(subject, export_id, scope_hash, format, nonce, expires_at)` | subject | Authorize an export |
| `mark_ready(operator, subject, export_id, manifest_hash, expected_version)` | operator | Commit to the produced package manifest |
| `acknowledge(subject, export_id, receipt_hash, expected_version)` | subject | Confirm receipt, close the export |
| `revoke(subject, export_id)` | subject | Withdraw before acknowledgement |
| `get_export`, `next_nonce`, `open_exports`, `audit_count` | none | Reads |

## Lifecycle
`Requested -> Ready -> Acknowledged`, or `Revoked` from `Requested`/`Ready`. Acknowledged and Revoked are terminal. Expired exports cannot progress.

## Replay resistance and idempotency
- The request hash is **domain separated** (domain tag, contract address, network id, subject, export id, scope commitment, format, nonce, expiry).
- A *new* export needs the subject's next nonce (`BadNonce` otherwise) and an expiry within 14 days.
- Re-sending an identical request, `mark_ready` or `acknowledge` returns the stored record without side effects and **without consuming another nonce**; a different payload for an existing id fails with `AlreadyExists` / `VersionConflict`.
- At most 5 open exports per subject (`CapExceeded`).

## Audit
Each state change extends a per-subject hash chain (`audit_head = sha256(domain || prev_head || seq || version || payload_hash)`), stored on the record and emitted in the event, so the off-chain export log can be proven complete and unaltered.

## Privacy
`scope_hash`, `manifest_hash` and `receipt_hash` are commitments. The file, categories requested, URLs and personal data never reach the chain. Subjects are keyed by address only.

## Events / errors
Events: `op_set`, `exp_req`, `exp_rdy`, `exp_ack`, `exp_rev`. Errors: `NotInitialized`, `AlreadyInitialized`, `Unauthorized`, `NotFound`, `AlreadyExists`, `InvalidInput`, `InvalidState`, `VersionConflict`, `BadNonce`, `Expired`, `CapExceeded`.

## Off-chain boundary
The backend must authenticate the subject (session plus wallet signature), build the package, encrypt it, deliver it through a short-lived signed link, and delete it after expiry. Only after the subject's own `request_export` succeeds may the operator produce a file. Operator key custody and link TTL are backend responsibilities.
