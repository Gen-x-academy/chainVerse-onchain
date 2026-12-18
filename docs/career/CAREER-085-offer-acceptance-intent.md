# CAREER-085: Record offer acceptance intent (On-chain)

## What this implements
Soroban privacy-minimized acceptance-intent primitive:
- Records candidate's explicit acceptance bound to exact `terms_hash` + `terms_version` + candidate identity + nonce + expiry.
- Authenticated action enforced by `candidate.require_auth()`; nonce and request marker provide replay resistance.
- No private offer/candidate documents or PII stored on-chain.

## Lifecycle / state
- `Recorded` on valid acceptance. Duplicate same request is idempotent.
- Rejects expired offers (`expires_at <= now`), reused nonce, conflicting request IDs, and duplicate acceptance attempts.

## Authorization
- Deny-by-default: admin grants tenant-scoped candidate identity.
- Candidate must be registered for tenant and must sign.

## Replay / idempotency
- `(tenant, offer, nonce)` uniqueness prevents nonce replay.
- `(tenant, offer, request_id)` marker with request hash gives idempotent retries and rejects conflicting payload reuse.

## Privacy / security
- Only hashes/IDs/versions/timestamps/addresses stored and emitted.
- No private payloads in logs/events.

## Rollout / rollback
- Deploy, initialize admin, grant candidate identities per tenant.
- Rollback: stop writes; off-chain systems use last recorded acceptance intent from contract/audit trail.

## Dependencies / cross-repo
- Corresponds to shared CAREER-085; off-chain owns offer delivery, identity verification UX, and legal document storage.
