# Sagapps contract demonstration

From the repository root, run the local demonstration with Bash, Python 3, Foundry 1.7.1, Solidity 0.8.26 and the pinned OpenZeppelin submodule.

```sh
bash contracts/script/defense.sh
```

The script starts a disposable Anvil instance on loopback port 19547 and stops it on exit. It deploys all three contracts, anchors a synthetic batch, funds the distributor with 35 test SGP and opens a one-payment epoch for 7 test SGP. The relayer submits a proof for a separate recipient. The script checks 7 test SGP received, 28 remaining and zero reserved, then simulates a duplicate call and checks for `AlreadyPaid`. It prints local transaction hashes. These disappear with the node and cannot be looked up on a public explorer.

This demonstration uses a synthetic commitment. The integrated database journey is a separate pre-payment test. See [local evidence](local-evidence.md).

For the individual tests below, if Forge is outside the shell path on the development Mac, run this first.

```sh
export PATH="$PWD/.local/foundry/node_modules/@foundry-rs/forge-darwin-arm64/bin:$PATH"
```

These tests deploy fresh contracts inside Foundry on local chain ID 31337. They need no wallet, signing credentials, public deployment or funds.

## Three-minute walkthrough

1. **Where do the tokens come from?** Run the constructor test and point to the transfer from the zero address to the treasury. One million test SGP at six decimal places equals 1,000,000,000,000 ledger units. The constructor is the only mint site. There is no upgrade function or price promise.

   ```sh
   forge test --root contracts --match-test testEntireSupplyMintedToTreasury -vvvv
   ```

2. **Who decides what gets paid?** The backend verifies private evidence and computes shares. The registry records a batch root. The publisher commits a payment root, total, evidence digest and policy digest. The distributor checks unreserved funding. A guardian can pause writes and an administrator can resume them.

   ```sh
   forge test --root contracts --match-test testOpenReservesOnlyAvailableFunds -vvvv
   ```

3. **Can a relayer redirect funds or pay twice?** Trace the opening of a 14 SGP epoch and the 7 SGP transfer. The relay caller differs from the recipient. Look for the token’s `Transfer`, the distributor’s `Paid`, then the expected `AlreadyPaid` reverts. Even a second epoch cannot reuse that payout ID. A proof binds chain, distributor, epoch, payout ID, recipient and exact units.

   ```sh
   forge test --root contracts --match-test testRelayPaysOnlyCommittedRecipientAndRejectsGlobalReplay -vvvv
   forge test --root contracts --match-test testFalseTransferRollsBackAndCanRetry -vvvv
   ```

4. **Do the numbers reconcile?** The stateful test independently tracks each payment, tries invalid calls and checks that paid plus remaining equals the initial total in every epoch. Combined outstanding reservations must stay within the token balance.

   ```sh
   forge test --root contracts --match-contract SettlementInvariantTest -vvv
   ```

## What this proves

The local tests exercise contract behavior with synthetic inputs. A valid Merkle proof shows membership in a committed set. It cannot establish that a phone measured the claimed radio conditions or that the publisher selected fair rewards. Those decisions belong to the off-chain verification and rewards services. Public transfers reveal amounts and addresses. The contract omits individual readings, cell IDs and account IDs. The app must wait for chain confirmation before reporting payment.

For the complete suite, run `forge test --root contracts -vvv`. The existing registry-only deployment script does not deploy the full settlement suite.
