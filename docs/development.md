# Local development

Use the [project specification](../spec/SPEC.md#commands) for the full target workflow. The [checklist](../tasks/todo.md) tracks what is implemented.

Use Git, stable Rust with the 2024 edition, Docker Compose v2 with PostgreSQL 17, Node 22, npm, JDK 17, the Android SDK and a physical Android 12+ device. Contract checks use Foundry and local Anvil chain 31337. Run commands from the repository root unless stated otherwise.

Copy .env.example to .env once. Fill database secrets locally. Compose reads .env automatically. For the server use a dedicated shell with exported values from the trusted local file. Only the public API origin and a limited public Mapbox token belong in Expo public variables. Keep signer keys in an external test keystore. Keep local manifests under contracts/deployments.

## Data separation

- **local** is the default loopback developer service. Use disposable databases and no real submissions.
- **synthetic** uses isolated fixtures and a controlled clock. Never count it as field evidence.
- **field** requires approved pilot settings, a separate database, TLS and confirmed service configuration. Never import synthetic records or development signers. Public deployments require separate authorization.

Use distinct database URLs for application and tests. Never point either at production. Never put a password, signed message, raw coordinate or private receipt in a test report.
