# LoggedOut Module

- Feature ID: `module-loggedout`
- Category: `module`
- Documentation status: `documented`
- Specification source: Wikijump-native behavior contract
- Behavioral authority: this specification; no live Wikidot contract exists for the module

## Purpose

Implement the Wikijump-native `LoggedOut` body module. The module renders its body only when the actual viewing actor is anonymous. It has no inverse authenticated-only form and no required arguments.

## Implementation contract

- The owning implementation is Deepwell runtime-module expansion, because inclusion depends on actor and render-cache state. FTML must not be changed to recognize this module.
- A valid invocation is a physical line of the form `[[module LoggedOut]]` followed by a body and a matching `[[/module]]`. The module name is case-insensitive. The invocation accepts no arguments.
- The module body is wiki source, not pre-rendered HTML. After inclusion, the body flows through the normal module, include, variable, and FTML pipeline.
- Anonymous viewer-aware renders include the body. Authenticated renders omit it. Internal fragment renders whose `viewer_user_id` is absent because no actor was resolved, rather than because an anonymous actor was resolved, also omit it. Persisted or otherwise viewer-independent compiled output always omits it; the omission is empty output rather than a viewer-dependent placeholder.
- A valid opener whose head contains any argument, and a valid opener without a matching closer, render the measured unknown-module error block for `LoggedOut` and suppress the candidate body. Unclosed use suppresses the remainder of the module body candidate so the anonymous-only text cannot leak through malformed markup. These failures must never render FTML's `TODO: module` placeholder.
- Uses inside code, literal, or otherwise protected regions are not executed. An invocation that does not start a physical line is not owned by this scanner; it remains on the existing literal or unknown-module boundary.
- Nested module openers inside the body count for closer balancing. Consequently nested body-bearing modules can be composed, and nested `LoggedOut` modules resolve recursively. The implementation is bounded at 64 recognized `LoggedOut` modules per render and a nesting depth of 8; exhaustion fails closed with the same unknown-module error shape.
- `[[module LoggedOut]]` sources are visibility-sensitive. They require runtime viewer rendering and are ineligible for anonymous article caching or viewer-independent composed output. This applies both to direct use and composition through includes or templates.
- When `enable_page_syntax` is false, such as syntax-only preview, the module is not expanded and remains source syntax.
- ListPages-selected content fragment renders do not carry proof of an actual anonymous viewer and fail closed by omitting the body. Raw full-content substitutions introduced only after the LoggedOut scanner are not executable as this module and cannot reveal the body.
- Rendering the module performs no mutation.

## Naming

`LoggedOut` is the public name because it is positive, actor-oriented, parallel to the existing viewer-dependent `ListUsers` vocabulary, and does not collide with any module specification or implementation in this repository. `AnonymousOnly` is more explicit about inclusion but longer and introduces a second synonym for the anonymous actor; the shorter actor-state name is therefore preferred.

## Known limitations

- The generated editor assist catalog is owned by the pinned FTML boundary. Because this module is deliberately implemented in Deepwell without changing FTML or regenerating that catalog, editor completion may not offer `LoggedOut` even though page rendering recognizes it.

## Suggested public TDD seams

- Saved-page and preview rendering through Deepwell's public page-view interfaces, with anonymous and authenticated sessions in both cache orders.
- Framerail browser evidence for a logged-out and logged-in viewer.

## Source inventory

This is a Wikijump-native feature requested as issue #2899. There is no frozen Wikidot documentation corpus source and no live Wikidot behavioral oracle.
