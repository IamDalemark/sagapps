# Local development

Use the [project specification](../spec/SPEC.md#commands) for the full target workflow. The [checklist](../tasks/todo.md) tracks what is implemented.

Use Git, stable Rust with the 2024 edition, Docker Compose v2 with PostgreSQL 17, Node 22, npm, JDK 17, the Android SDK and a physical Android 12+ device. Contract checks use Foundry and local Anvil chain 31337. Run commands from the repository root unless stated otherwise.

Copy .env.example to .env once. Fill database secrets locally. Compose reads .env automatically. For the server use a dedicated shell with exported values from the trusted local file. Only the public API origin and a limited public Mapbox token belong in Expo public variables. Keep signer keys in an external test keystore. Keep local manifests under contracts/deployments.

## Data separation

- **local** is the default loopback developer service. Use disposable databases and no real submissions.
- **synthetic** uses isolated fixtures and a controlled clock. Never count it as field evidence.
- **field** requires approved pilot settings, a separate database, TLS and confirmed service configuration. Never import synthetic records or development signers. Public deployments require separate authorization.

Use distinct database URLs for application and tests. Never point either at production. Never put a password, signed message, raw coordinate or private receipt in a test report.

## Local service and PostgreSQL

Fill POSTGRES_PASSWORD with a unique URL-safe random value. Under the default settings the two URLs use postgres://sagapps:PASSWORD@127.0.0.1:55432/ followed by sagapps and sagapps_test respectively. Replace PASSWORD locally. Compose provisions both databases on first volume initialization. Changing environment values does not change an existing database password. Tests check the parsed destination before migrating and require the loopback sagapps_test database. Never share it with the application.

```sh
set -a
. ./.env
set +a
docker compose up -d --wait db
cargo test --manifest-path backend/Cargo.toml --locked --test database
cargo run --manifest-path backend/Cargo.toml --locked --bin sagapps -- migrate
cargo run --manifest-path backend/Cargo.toml --locked --bin sagapps -- serve
```

From another terminal run `curl --fail http://127.0.0.1:8080/v1/health`. The response should be `{"status":"ok"}`. Press Ctrl+C to stop the service. Run `docker compose stop db` to stop the local database without deleting its volume.

For the Android build use mobile/.env with EXPO_PUBLIC_API_URL set to the reachable HTTPS origin (no path or credentials) and EXPO_PUBLIC_MAPBOX_TOKEN set to a restricted public pk. token. Never copy server configuration to mobile/.env.

Run `npm ci --prefix mobile` before building Android. The install script keeps the Expo location task’s exact coordinates in transient Android jobs. The Android build compiles TaskManager and its application loader from source so the change is included in the APK.

## Local contract checks

Initialize the pinned OpenZeppelin dependency with `git submodule update --init -- contracts/lib/openzeppelin-contracts`. Use Foundry 1.7.1, Solidity 0.8.26 and the Paris EVM target. On Apple Silicon this isolated setup leaves the global toolchain untouched.

```sh
npm install --prefix .local/foundry --ignore-scripts --no-audit --no-fund --save-exact @foundry-rs/forge-darwin-arm64@1.7.1 @foundry-rs/cast-darwin-arm64@1.7.1 @foundry-rs/anvil-darwin-arm64@1.7.1
export PATH="$PWD/.local/foundry/node_modules/.bin:$PATH"
HOME="$PWD/.local/foundry" forge test --root contracts --match-contract EnvironmentTest -vvv
anvil --chain-id 31337 --silent
```

In another shell with the same PATH, verify `cast chain-id --rpc-url http://127.0.0.1:8545` returns 31337. Stop the local node after testing. Never use generated development accounts outside Anvil.

### Local settlement suite

Use a fresh loopback Anvil instance on chain 31337. This deployment includes its own registry. Skip the separate registry deployment below when using the suite. Create a dedicated encrypted Foundry account named `sagapps-local` for the test treasury if needed with `cast wallet new "$HOME/.foundry/keystores" sagapps-local`. Keep the password and keystore outside the project.

Export four different unlocked addresses from `cast rpc --rpc-url http://127.0.0.1:8545 eth_accounts` as `SAGAPPS_REGISTRY_ADMIN`, `SAGAPPS_REGISTRY_PUBLISHER`, `SAGAPPS_GUARDIAN` and `SAGAPPS_RELAYER`. The treasury must be separate. Run these commands from the project root with the same Foundry home for Cast and Forge.

```sh
mkdir -p contracts/deployments
export RPC_URL=http://127.0.0.1:8545
export SAGAPPS_TREASURY="$(cast wallet address --account sagapps-local)"
cast rpc --rpc-url "$RPC_URL" anvil_setBalance "$SAGAPPS_TREASURY" 0x56bc75e2d63100000
(cd contracts && forge script script/Deploy.s.sol:Deploy --rpc-url http://127.0.0.1:8545 --broadcast --account sagapps-local)
TEST_ANVIL_URL="$RPC_URL" cargo test --manifest-path backend/Cargo.toml --locked --test chain -- --include-ignored
TEST_ANVIL_URL="$RPC_URL" TEST_ANVIL_MANIFEST="$PWD/contracts/deployments/suite.json" cargo test --manifest-path backend/Cargo.toml --locked --test proofs anvil_anchor -- --ignored
```

Forge can write the ignored `contracts/deployments/suite.json` during simulation. Only use it after a successful broadcast and fresh-chain check. Compare its addresses with the deployment receipts and expected accounts. The check verifies the chain, three runtime hashes, distributor dependencies, six decimals, registry and distributor roles, and 35,000,000 available units (35 test SGP). The relayer is permissionless and the treasury funds the distributor once. Neither holds a contract role by default.

Set `SAGAPPS_REGISTRY_MANIFEST` to the absolute suite path and `SAGAPPS_REGISTRY_ADDRESS` to its registry before starting the worker with `CHAIN_ID=31337`. The worker rechecks the suite before anchoring. Registry-only manifests still support anchoring but cannot supply settlement funding. Redeploy after resetting Anvil. Never reuse commitments from a different registry.

### Daily proof batches

After migrating, set `CHAIN_ID=31337` and `SAGAPPS_REGISTRY_ADDRESS` to the deployed local BatchRegistry address (0x followed by 40 hex digits). Restart the server after configuration changes. Verify the address before enabling it because the address is part of every frozen commitment. This step makes no RPC calls or on-chain writes.

The worker checks closed UTC decision days at startup and after midnight UTC. A late decision joins the next unfrozen day. Failed freezes retry after a minute. An unset or invalid local configuration disables freezing. The worker still checks expiry every minute, reports the number of unbatched readings in their final 24 hours and deletes private receipts at the 30-day capture deadline. Account erasure also removes private receipts. Opaque evidence handles remain for credit reconciliation.

### Local anchoring and receipts

Only use a disposable, loopback Anvil instance on chain 31337. With Foundry on PATH, choose different unlocked development accounts for the administrator and publisher. Keep their private keys out of the server. From the repository root, after exporting the two addresses as `SAGAPPS_REGISTRY_ADMIN` and `SAGAPPS_REGISTRY_PUBLISHER`, run the following.

```sh
mkdir -p contracts/deployments
export RPC_URL=http://127.0.0.1:8545
(cd contracts && forge script script/Deploy.s.sol:DeployBatchRegistry --rpc-url "$RPC_URL" --sender "$SAGAPPS_REGISTRY_ADMIN" --unlocked --broadcast)
export SAGAPPS_REGISTRY_MANIFEST="$PWD/contracts/deployments/registry.json"
```

Check the published address and runtime code hash against the local deployment. Set `SAGAPPS_REGISTRY_ADDRESS` to the registry in this manifest and restart the migrated server. Only set the manifest variable when ready to enable local writes. The worker rechecks identity and reads the registry before sending. It uses the unlocked Anvil publisher. Watch for operator alerts and keep mining until the finalized block includes the write. Use `TEST_ANVIL_URL="$RPC_URL" cargo test --manifest-path backend/Cargo.toml --locked --test proofs -- --include-ignored` with the dedicated test database to exercise local writes and mine blocks.

`GET /v1/batches/{0x-prefixed batch ID}` returns chain ID, root, transaction hash and status. `GET /v1/me/receipts/{reading UUID}` requires the owner's bearer token. It returns status until confirmation and a private JSON receipt while retained. Keep receipts out of logs and shared caches. An export can disclose location and time.

## Local accounts

Run the migration command again after pulling schema changes. Register using a synthetic email and a 12–128 byte password. The development server writes a six-digit verification code to the local mail table. No message is sent externally. Query only your own test address, replacing the example.

```sh
docker compose exec db psql -U sagapps -d sagapps -c "SELECT code FROM local_mail WHERE email='demo@example.test' AND purpose='verify';"
```

Verify within ten minutes. Codes are single-use with five attempts. After login, use the authenticated GET /v1/me response to find the synthetic operator account ID. To seed that verified account, export SAGAPPS_OPERATOR_ID with that UUID before starting the service, then unset it in the shell. Operators can grant access only to another verified account. The test build refuses field mode and public binding. Keep development mail and tokens out of logs.

## Local Android wallet journey

Use a local API and a verified synthetic account without a linked wallet. Install the Sagapps Android build on the test device and start with Sagapps signed out. Build and install the separate signer fixture. It signs localhost challenges for chain 31337 with a public disposable key and has no network permission.

```sh
mobile/android/gradlew -p e2e/test-wallet assembleDebug
adb install -r e2e/test-wallet/build/outputs/apk/debug/SagappsTestWallet-debug.apk
maestro test e2e/wallet.yaml
```

Set `MAESTRO_WALLET_EMAIL` and `MAESTRO_WALLET_PASSWORD` in the shell to the synthetic credentials before running Maestro. The journey selects the fixture, rejects a replay and unlinks the wallet. Use a disposable local database for repeat runs.

### Verify a receipt from phone History

Configure the development build with `EXPO_PUBLIC_REGISTRY_ADDRESS` and `EXPO_PUBLIC_REGISTRY_CODE_HASH` from the verified local manifest. Set `EXPO_PUBLIC_PROOF_RPC_URL` to a separately operated, read-only HTTPS origin without credentials. Allow only `eth_chainId`, `eth_getCode`, `eth_getTransactionReceipt`, `eth_getBlockByNumber`, `eth_blockNumber` and `eth_call`. Keep the unlocked Anvil node bound to loopback. Never expose its write interface to the phone. Restart Metro after changing public configuration.

In History, select **Check receipt** on an accepted reading. The phone compares the payload digest with History, rebuilds the proof, checks the deployment, event and block, and reads the root from the registry. Only a verified receipt enables **Export receipt**. The resulting JSON contains private reading information. A local export is outside the server's deletion lifecycle.
