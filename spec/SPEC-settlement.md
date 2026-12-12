# Sagapps · Test SGP distribution and reconciliation — V1

**Draft** · [`settlement`](capability-map.md) · Depends on [`identity`](SPEC-identity.md), [`proofs`](SPEC-proofs.md), [`rewards`](SPEC-rewards.md)

## Objective

Transfer only eligible, funded balances to confirmed test wallets. Make batch and transfer totals auditable without publishing which locations a wallet visited.

## Contracts and authority

Use an [ERC-20](https://docs.openzeppelin.com/contracts/5.x/erc20) named Sagapps Test Token, symbol SGP, six decimals and a fixed example supply of 1,000,000 test SGP minted once to a test treasury. No post-deployment mint or upgrade function. Use a separate distributor with an immutable token and registry. The treasury pre-funds it. An administrator manages roles. A publisher opens distributions, a guardian pauses new writes, an administrator resumes, and a relayer spends native test gas. Check chain, bytecode hashes, token decimals, addresses and remaining funding before writes. Do not use SGP as the network gas currency.

| Contract call | Authorization, effect and event |
| --- | --- |
| `openEpoch(bytes32 id, bytes32 root, uint256 total, bytes32 evidenceDigest, bytes32 policyDigest)` | Publisher only. Reject reused or zero IDs, empty commitments, zero totals and insufficient unreserved funding. Reserve total once. Emit `EpochOpened` with all arguments. |
| `pay(bytes32 id, bytes32 payoutId, address recipient, uint256 units, bytes32[] proof)` | Anyone may relay the exact committed payment. Validate the root, unused global payout ID, positive amount, nonzero recipient and epoch remainder. Mark paid and reduce reserved units before safe transfer. Revert atomically on failure. Emit `Paid(id,payoutId,recipient,units)` alongside ERC-20 `Transfer`. |
| `epoch(bytes32 id)`, `isPaid(bytes32 payoutId)` | Public reads return epoch commitments, total and remaining units, or payment status. Writes have no return value. |
| `pause()`, `unpause()` | Guardian pauses opening and payment. Administrator resumes after reconciliation. Emit pause and role change events. Reads stay available. |

The distributor checks payment membership and funding. The Rust publisher is responsible for verifying evidence and allocations. It cannot prove truthful radio observations on-chain. Publish a pilot-wide manifest with the sorted list of confirmed registry batch IDs and roots, allocation policy digest, aggregate credit totals by kind, epoch totals and transaction references. The manifest must not pair a wallet with a reading, carrier, cell, area or individual revenue event. Public wallets, timing and amounts can still permit correlation. Explain this before linking.

## Payout lifecycle

1. Each day select open credits with confirmed evidence and a verified linked wallet. Verify every referenced registry root. Require all supported readings for each selected credit, including revenue awards. Group by account and wallet version. Reserve exact credits in one transaction, snapshot the address and assign a random 32-byte payout ID. Hold missing-wallet, unfunded and unconfirmed credits with a visible reason.
2. Freeze a pilot-wide epoch. Its evidence digest is Keccak-256 of ABI-encoded sorted unique `(bytes32 batchId, bytes32 root)[]`. Policy digest commits to the versioned allocation rules and aggregate earning totals using canonical JSON. Use the proof module's double-hash and sorted-pair algorithm for payouts with ABI types `bytes32,uint256,address,bytes32,bytes32,address,uint256` for Keccak-256 of UTF-8 `SAGAPPS_PAYOUT_V1`, chain ID, distributor, epoch ID, payout ID, recipient and units respectively. The sum of leaves equals the epoch total.
3. Check account and wallet version again before opening. Rebuild a still-private epoch on a changed link or deletion, releasing affected reservations only when no opening transaction could have landed. After broadcast never redirect a committed wallet. Explain this point of irrevocability in Settings and Earnings. Do not publish individual proofs in the manifest.
4. Submit the opening transaction, wait for confirmation, then relay valid payouts. Store intent, chain, sender, nonce, signed transaction hash and durable status before broadcasting. Serialize signer nonces. After timeout query transaction receipt, contract state and matching events before retrying the same intent. A timeout alone never releases a hold or generates another payout ID.
5. For registry and payment transactions, require a successful canonical receipt, matching contract event and state, plus a finalized block covering it when supported. Otherwise require 12 subsequent canonical blocks on testnet as a provisional pilot rule. On Anvil explicitly mine the required blocks. Reconcile block hashes before crediting. A pre-confirmation reorg moves the attempt back to pending. A discrepancy after confirmation pauses distribution for review and compensating ledger action.
6. Confirm once against the expected `Paid` and token transfer. Retry reverted payments under their original epoch after resolving cause. A live claimable proof remains reserved. Release a failed private epoch only with evidence that no actionable commitment exists. Preserve unrelated measurement and map service during a chain outage.

## Data and interfaces

Own `epochs`, `payouts`, `transaction_attempts` and `chain_checkpoints`. Enforce uniqueness on payout ID, epoch ID and chain/transaction/log index. `GET /me/payouts` exposes the owner's state, masked destination, amount, testnet link and retry explanation. `GET /epochs/{id}` serves the public manifest. `POST /admin/settlement/reconcile` replays a bounded block range under operator authorization without creating a second payment. Compare total funded less confirmed transfers to the distributor balance and open obligations. Treat unsolicited deposits as a separately reconciled surplus.

## Contract acceptance matrix

Local evidence must include successful opening and payment, correct events and balance delta, unauthorized publisher, duplicate epoch, underfunding, invalid recipient, altered amount, cross-chain or cross-contract replay, duplicate payout, pause and resume, and a failed token transfer with no consumed claim. Combine with the registry suite. Testnet evidence must identify the chain and contracts and record both the registry write and payment hashes. Do not log signing material.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/settlement/` is `cargo test --manifest-path backend/Cargo.toml --test settlement`.

Run `forge test --root contracts --match-contract DistributorTest -vvv` and `forge test --root contracts --match-contract SettlementInvariantTest -vvv`. Exercise restart, nonce collision, mismatched event and temporary RPC loss against Anvil plus the Rust ledger.

## Success criteria

- One eligible 3 SGP credit group increases its linked wallet by exactly 3,000,000 units. Resubmitting from a second relayer cannot change the balance.
- A missing anchor, wrong chain, stale wallet version, changed proof or paused contract fails closed. No call transfers value to a substituted address.
- E6 survives a lost RPC response after broadcast. Replaying the event range yields one paid posting. A removed block before confirmation never becomes a final paid entry.
- At every step reserved on-chain units are covered by the contract balance. The sum of confirmed payments plus remaining units equals each opened epoch's total. The public manifest has no per-person location mapping.

## Boundaries

Always use isolated test keys and verify contract identity and payment events. Ask first before a public deployment, role handoff or changing finality rules. Never send mainnet transactions, request a contributor key or release an ambiguous payout hold.

## Out of scope (deferred)

Cash-out, production signing infrastructure, mainnet issuance and recovery of irretrievably lost-wallet payments require separate controls.

## Open questions

Who holds each test role, and which confirmed peaqEVM RPC, explorer, test funds and finality policy will the team use?
