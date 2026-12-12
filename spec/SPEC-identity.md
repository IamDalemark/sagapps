# Sagapps · Accounts, consent and wallet ownership — V1

**Approved** · [`identity`](capability-map.md) · No module dependencies

## Objective

Let people browse anonymously, contribute on their own terms and designate a wallet without surrendering a key. A buyer grant alone must never authorize viewing private evidence.

## Journeys and state

- Guests can access public data. Registration creates a contributor using email and password. Only enrolled pilot contributors may turn on collection. Other accounts see the public map and an enrollment status. Normalize email, verify with a single-use code valid for ten minutes and limit attempts to five. Use a local mail sink for test runs. Return generic responses to verification and recovery requests. Use [Argon2id password hashing](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) with unique salts. Rate-limit login by account and origin.
- Operators grant the buyer role. A deployment seed creates the first operator. No self-assigned privileged roles. Issue 15-minute opaque access tokens and rotating 30-day refresh tokens. Store only token digests server-side and protect device credentials with SecureStore. Revoke the token family on reuse, password reset, logout or deletion.
- Explain collected fields, purpose, data costs, retention, aggregation, public wallet visibility and withdrawal. Default to collection off. Manual measurement needs consent and foreground permission. Background collection and automatic speed probes require separate switches. A device denial never blocks the public map.
- Track a monotonic consent revision per account and purpose. Pause immediately on device, cancel active work and discard queued captures on withdrawal, logout or deletion. Sync revocation before any later upload. Reject stale consent at ingestion even after re-enabling. A pause preserves previously accepted evidence and credits.
- Wallet linking is optional until payout. Require recent reauthentication, then sign a domain-bound, single-use, five-minute challenge with an external EVM test wallet via mobile deep link. Follow [ERC-4361 message fields](https://eips.ethereum.org/EIPS/eip-4361) including URI, address, chain, nonce and expiry. Bind to the authenticated session and explicit link action. Verify recovered address, reject duplicates across accounts and notify the owner of changes. Only externally owned accounts in V1. No seed phrase or signer key enters Sagapps.
- Deletion shows which chain records persist and which unclaimed test rewards will lapse. Require reauthentication and explicit confirmation. Revoke sessions immediately, disable further collection and dispatch erasure to all owners. A transfer already broadcast can still settle. Erase account mappings, including wallet and installation links, within the shared window.

## Data and interfaces

Own `accounts`, `role_grants`, `sessions`, `installations`, `consent_revisions`, `wallet_challenges` and `wallet_links`. Use a random app installation key pair in [Android Keystore](https://developer.android.com/privacy-and-security/keystore), with a server-issued installation ID. Reinstallation requires new registration. It does not prove a distinct human.

| Route | Required behavior |
| --- | --- |
| `POST /auth/register`, `/auth/verify`, `/auth/login`, `/auth/refresh`, `/auth/logout` | Issue or revoke scoped sessions. Authentication flows use single-use codes or token rotation where applicable. |
| `POST /me/installations`, `PUT /me/consents`, `GET /me` | Bind installation, compare expected revision, return current switches, roles and masked wallet. |
| `POST /me/wallet/challenge`, `POST /me/wallet/confirm`, `DELETE /me/wallet` | Apply the verified link or unlink for future payout reservations. Increment wallet version. |
| `POST /admin/buyer-grants`, `POST /admin/pilot-enrollments`, `DELETE /me` | Check operator role for grants and current owner for erasure. Record audit outcome. |

Provide `authorize(principal, action, resource)`, `collectionGrant(account, installation, revision)` and `walletSnapshot(account)`. Emit `ConsentChanged`, `WalletChanged` and `AccountErasureRequested` after commit.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/identity/` is `cargo test --manifest-path backend/Cargo.toml --test identity`.

Use a fake clock, signed challenge fixtures and device permission tests.

## Success criteria

- A visitor sees the map with zero collection or wallet prompts. A buyer cannot promote themselves or access another account.
- A refreshed session rejects its old token. A replayed, wrong-domain, wrong-account or expired signature never changes a link.
- Withdrawal while offline wipes the queue. A stale revision sent from another installation fails after sync.
- E1 and E7 pass, including the case where the account had a payout in flight.

## Boundaries

Always record the policy shown and the user's affirmative action. Ask first before adding identity providers or collecting new identifiers. Never require a wallet to view the map or measure service.

## Out of scope (deferred)

Social sign-in, custodial wallets and contract wallets need separate recovery and signing flows.

## Open questions

Which mail delivery service will replace the local test sink in the field pilot?
