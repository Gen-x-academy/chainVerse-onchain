# CAREER-123: Implement Expiring Hiring Authority Grants

## Goal
Provide deny-by-default, time-bounded hiring authority grants for Career marketplace actors: recruiter, offer signer, finance approver, credential issuer, and dispute resolver.

## Contract
- `contracts/career-hiring-authority` (aliases: `career-authority`, `career-authority-grants`, `career-hiring-grants`)
- Methods: `initialize`/`init`, `grant_authority` (and aliases), `revoke_authority` (and aliases), `has_authority` and aliases, `get_grant`/`get_authority`, `version`.

## Grant fields
- grantor, grantee, scope, authority, not_before, expires_at, revoked, version.

## Lifecycle / Invariants
- A grant is active only when not revoked and `not_before <= now < expires_at`.
- Expired or future grants cannot authorize calls.
- Renewal cannot move `not_before` earlier; scope and authority are part of the storage key, so renewal cannot silently widen scope.
- Revocation sets `revoked = true` and increments version; historical grant records remain queryable.

## Privacy
- Stores only addresses, scope commitments, authority kind, timestamps, and version.
- No resumes, answers, identities, interview content, accommodations, or private terms on-chain.

## Security / Limits
- Bounded TTL via persistent storage extension.
- Admin-only grant/revoke with `require_auth`.
- Deny-by-default for unknown grants.
