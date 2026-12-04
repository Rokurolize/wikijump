# Local administration module policy

Wikijump's local Wikidot emulator administers only the current local site. Captured administration markup must not become a remote, cross-site, or platform-global write; missing actor or site context fails closed. Concrete module rendering, connector, authorization, and Clone boundaries are enforced by the Deepwell and Framerail test suites.

A future local source/target workflow must use local site identities, ordinary authorization, CSRF, and an atomic database transaction. It is not part of Wikidot network parity.
