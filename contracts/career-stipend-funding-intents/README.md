# Career Stipend Funding Intents (CAREER-093)

Soroban contract for creating replay-safe stipend escrow funding intents.

## Scope
- Creates a funding intent tied to verified employer (payer), placement/schedule IDs, asset, amount, expiry, and release-condition hash.
- Stores only IDs, addresses, hashes, amounts, expiry, and state. No private financial documents or PII.

## Lifecycle
- `initialize(admin)`.
- Admin grants/revokes tenant roles (`Employer`, `FinanceAdmin`).
- `create_funding_intent` creates a pending intent (replay-safe by `request_id`, versioned).
- `cancel_intent` cancels pending intent before confirmation (versioned, reason hash recorded).

## Authorization & privacy
- Deny-by-default role checks; tenant-scoped keys.
- No private payloads in events/logs; events emit IDs, actor, state, version only.

## Safety
- Stable errors for auth, tenant/state/version conflicts, invalid amount/expiry, replay conflicts.
- Request markers prevent duplicate intent creation on retries.
- TTL extended on persistent records.

## Dependencies / rollout
- Depends on CAREER-092 schedule existing off-chain/on-chain as an agreed reference (schedule_id carried).
- CAREER-094 consumes intent state to confirm funding.
- Rollback: revoke roles and cancel pending intents.
