# Sagapps · Verified batch registry and private receipts — V1

**Approved** · [`proofs`](capability-map.md) · Depends on [`verification`](SPEC-verification.md)

## Objective

Allow a contributor to independently check that a specific verified reading was included in a batch whose public commitment has not changed. Buyers may inspect the release period's batch references without seeing the underlying locations.

## Evidence and receipt format

Allocate each verified fact once to the next UTC daily batch by decision time. Use one pilot-wide group across areas and carriers. Never group public transactions by cell or account. Skip empty batches. Persist a frozen manifest before sending. The app shows waiting, submitted, confirmed or delayed and lets the owner export a receipt while private material exists.

1. Define the accepted observation digest over [RFC 8785 canonical JSON](https://www.rfc-editor.org/rfc/rfc8785) of the signed envelope payload without the signature. Use Keccak-256 and integer units. Preserve the signed payload with the private receipt. Before verification the submitting device can retain its own digest.
2. Generate a fresh random 32-byte salt and a per-reading random owner reference privately associated with the account. Encode a versioned domain, chain ID, registry address, batch ID, owner reference, observation digest, verification policy digest, eligible field mask and salt with Solidity `abi.encode`. Use fixed types `bytes32,uint256,address,bytes32,bytes32,bytes32,bytes32,uint256,bytes32` in that order. Domain is Keccak-256 of UTF-8 `SAGAPPS_READING_V1`.
3. Double-hash the encoded bytes with Keccak-256. Sort leaves lexicographically. Hash each adjacent pair as Keccak-256 of the lower then higher 32-byte hash, carrying the final odd hash unchanged. Provide siblings for each actual merge. Check against [OpenZeppelin MerkleProof](https://docs.openzeppelin.com/contracts/5.x/api/utils/cryptography). A single leaf is its own root. The verification policy digest is Keccak-256 of its canonical JSON document. Set mask bits 0–4 in order for observed service state, download, upload, latency and signal. All other bits must be zero.
4. A receipt contains the private fields needed to rebuild the leaf, siblings, network, contract, batch identifier, transaction and block reference. Verify the original digest against the submitted payload and the reconstructed root against an independently read contract. Clearly warn that sharing a receipt can reveal location. Private proofs establish inclusion for the holder. They do not publicly identify a submitter.

## Data and interfaces

Own `proof_batches`, `batch_members` and `anchor_attempts`. A unique reading ID belongs to one batch. Random opaque batch IDs, chain, registry, root, state, block hash and transaction hash survive private material expiry. Assign an independent random evidence handle per reading at verification. Index the handle to the frozen batch ID without retaining a cell or account. Keep that index until outstanding credits reconcile. Before evidence expiry alert on any verified reading still missing a frozen batch. Never invent a replacement payload after expiry. A lost RPC response triggers a registry lookup before retry. Same ID and same root reconcile. Any differing root halts that batch and alerts an operator. Use the shared chain confirmation rule. Owner deletion removes the mapping and private material, leaving only opaque public commitments.

| Interface | Caller and effect |
| --- | --- |
| `anchorBatch(bytes32 id, bytes32 root)` | Registry publisher only. Reject zero values or reused IDs. Store a write-once root and emit `BatchAnchored(id, root)`. No return value. |
| `rootOf(bytes32 id) → bytes32` | Anyone can read. Zero denotes absent. No update or deletion function. |
| `GET /me/receipts/{readingId}` | Owner only. Return pending state or proof material. Exclude peers. |
| `GET /batches/{id}` | Public transaction, root, chain and status only. |
| `confirmedBatch(evidenceHandle)` | Internal reference used by settlement. Emit `BatchConfirmed` once after finality. |

Keep publisher and role administrator distinct. Emit grant and revocation events. Disable new writes on key compromise while preserving reads. Do not expose contributor IDs, individual leaf lists, cell counts or receipt URLs on-chain.

## Engineering and testing

The [shared specification](SPEC.md) supplies the stack, commands, layout, style rules, test gates and boundaries. The focused integration target for `backend/src/modules/proofs/` is `cargo test --manifest-path backend/Cargo.toml --test proofs`.

Run `forge test --root contracts --match-contract BatchRegistryTest -vvv` and share known byte vectors across Solidity, Rust and TypeScript. Include 1, 2, 3 and 5 leaves, odd branches and a leading-zero digest.

## Success criteria

- An authorized write emits the expected event. A stranger, duplicate ID or zero root reverts and leaves state unchanged.
- A genuine private receipt verifies across all three clients. Changing one byte of the reported speed, owner reference, salt, sibling or chain fails E4.
- An observer cannot retrieve a receipt by guessing another person's ID. A public registry read contains no coordinates, account IDs or readable measurement payloads.
- E6 recovers after a dropped response without a second anchor. E7 preserves the root after erasure.

## Boundaries

Always compare against a confirmed contract root. Ask first before changing canonicalization or exposing new public metadata. Never put raw evidence, deterministic account hashes or unsalted location hashes on-chain.

## Out of scope (deferred)

Proofs of completeness, zero-knowledge statements and independent validation of report calculations need additional trust design.

## Open questions

Which independently maintained RPC and explorer will contributors use to check testnet inclusion?
