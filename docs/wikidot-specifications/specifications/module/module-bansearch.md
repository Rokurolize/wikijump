# BanSearch Module

- Feature ID: `module-bansearch`
- Category: `module`
- Documentation status: `native-no-live-contract`
- Specification source: Wikijump-native product contract for issue #3272
- Behavioral authority: this native specification; no live Wikidot behavior is claimed or implied

## Purpose

Implement the `BanSearch` transparency module. It lets an authenticated viewer check one named user at a time and reports whether that user is a member of the current site, a guest, or currently banned. It never lists bans and never accepts a set of users.

## Implementation contract

- The module recognizes a physical-line invocation of `[[module BanSearch]]` or `[[module BanSearch user="user-slug"]]` case-insensitively outside literal regions. The optional `user` argument is a prefill for the lookup form only; rendering the page never performs a lookup.
- The module has no body. A valid invocation accepts at most one `user` argument, written with a nonempty double-quoted value of at most 128 characters. Unknown arguments, duplicate `user` arguments, other quoting forms, malformed heads, inline uses, and body-bearing uses remain literal source and do not execute.
- The initial expansion is a static form shell in `div.ban-search-module` with one text input named `user` and one submit control. The shell contains no membership, ban, viewer, or reason data and is therefore safe for viewer-independent article HTML caches.
- A lookup is performed only when the viewer submits the form. The browser continuation posts exactly one `user` field through the native `moderation/BanSearchModule` connector surface. Empty input, missing input, duplicate input, additional user fields, wildcard-shaped input, or input naming multiple users is refused without a lookup.
- Lookup input is interpreted as a user slug after ordinary trimming. Deleted, missing, imported-deleted, and otherwise unresolvable user names produce the guest response; the response does not separately reveal account existence.
- The outcome `banned` means the named user has an active unexpired site ban. An active ban takes precedence over membership. The outcome `member` means the named user is not actively banned and has an active site-membership relation. The outcome `guest` means the named user is not actively banned and is not a member, including when the name does not resolve to a live user.
- For `banned`, the response may include the ban's nonempty public reason. It never includes the private reason, a user ID, staff identity, expiration metadata, or any other ban-list data. For `member` and `guest`, no reason is shown.
- Rendering performs no mutation. The lookup continuation writes audit and rate-limit state because it is an explicit viewer action, not because page HTML was rendered.
- The continuation requires an authenticated viewer. Anonymous requests receive the sign-in response and perform no lookup.
- The continuation is rate-limited server-side at 10 attempts per authenticated viewer per site per rolling 60-second window. This is a conservative deployment default awaiting real usage data, not a claimed Wikidot behavior. Once the limit trips, the response is a generic rate-limit response that contains no indication of whether any probed name is banned, a member, or a guest.
- A site-level `ban_search_enabled` setting defaults to true. Setting it false disables lookups for that site: after authentication and throttle accounting, the continuation returns a generic unavailable response without resolving the requested user. Staff ban-management surfaces remain available to authorized staff.
- Ban metadata has separate `public_reason` and `private_reason` strings. Existing rows whose legacy single `reason` string predates the split migrate that string to `private_reason` and receive an empty public reason, because the old reason was never written as public transparency copy.
- Staff-facing ban create and batch-create surfaces accept both reasons. The public reason is the only reason the module may display. The private reason is visible only through permission-checked staff ban detail surfaces; subject self-access receives the public reason only.
- Every valid authenticated lookup attempt writes one typed `ban_search.lookup` audit event. The audit projection contains the outcome, the actor, the site, and the resolved subject user ID when resolution happened. It never contains the submitted spelling, public reason, private reason, or raw extension fields. IP addresses remain visible only to platform staff under the R7 audit projection rules. Rate-limited and disabled attempts are audited with those outcomes and no subject resolution.
- Lookup continuation responses are uncached (`no-store`) and are not part of article HTML. No lookup outcome enters Deepwell's article cache, Framerail's response cache, or a shared browser cache.
- Syntax-only preview must not execute the module or emit the form shell.
- One module render scans at most 64 valid invocations; further valid invocations remain literal. This bounds generated form markup without querying any moderation data.
- The editor completion and hover catalog includes the module as an application-provided native module.

## Suggested public TDD seams

- Reason-split creation, staff detail, module response, cache, and audit-projection tests.
- Single-user member, guest, banned, unknown-user, duplicate-input, and no-listing tests.
- Server-enforced rate-limit tests proving tripped responses reveal no user state.
- Site-disabled tests proving no user resolution while staff ban detail remains available.
- Audit-read tests proving every valid authenticated lookup has exactly the typed redacted projection.
- Saved-page rendering and syntax-only preview tests proving the initial shell is static and lookup-free.
- Framerail connector tests for anonymous, malformed, disabled, rate-limited, member, guest, and banned submissions.
