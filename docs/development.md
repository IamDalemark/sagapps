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
cargo run --manifest-path backend/Cargo.toml --locked --bin sagapps -- serve
```

From another terminal run `curl --fail http://127.0.0.1:8080/v1/health`. The response should be `{"status":"ok"}`. Press Ctrl+C to stop the service. Run `docker compose stop db` to stop the local database without deleting its volume.

For the Android build use mobile/.env with EXPO_PUBLIC_API_URL set to the reachable HTTPS origin (no path or credentials) and EXPO_PUBLIC_MAPBOX_TOKEN set to a restricted public pk. token. Never copy server configuration to mobile/.env.
