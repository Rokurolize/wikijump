# External integration policy

Wikijump's local Wikidot emulator does not execute third-party tracking code or externally hosted executable widgets. Imported metadata may record that the original site used an integration, but rendering that metadata remains inert unless a local, permission-aware, network-safe adapter implements it.

External theme stylesheets are browser-direct resources: Wikijump owns HTTPS and host admission, CSP, and effective-theme freshness, while the browser owns redirect, timeout, MIME, transfer-size, and other resource failures. `framerail/tests/external-integration-policy.test.ts` enforces the mechanical boundary, including no tracking beacon, no proxying, no stale stylesheet reuse, and built-in fallback for disallowed values.
