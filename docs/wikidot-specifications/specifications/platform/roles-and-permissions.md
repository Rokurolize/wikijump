# Roles and permissions

- Feature ID: `roles-and-permissions`
- Category: `platform`
- Documentation status: `high-level-documentation`
- Specification source: frozen local Wikidot documentation corpus
- Behavioral authority: documentation-derived; live Wikidot wins if tested behavior conflicts

## Purpose

Implement the documented Wikidot capability “Roles and permissions” and its user-visible configuration, state, permissions, and output.

## Implementation contract

- The public route, UI, persistent state, permissions, and user-visible side effects MUST match the documented contract.
- Account, site, category, page, and actor context MUST be enforced at the public service boundary.
- Browser behavior MUST be tested when the feature exposes navigation, dynamic controls, or intermediate visible states.

Every explicit default, accepted value, rejected value, alias, limit, interaction, output form, URL form, permission rule, and stated limitation in the evidence below is part of this specification. Examples are conformance fixtures. Text that merely describes the documentation site or presents a live demo is informative rather than normative.

If the documentation is silent or contradictory, the implementation MUST fail closed or preserve the existing literal behavior until a live Wikidot experiment supplies a stable expectation. The spec and catalog must then be updated with that evidence.


## Suggested public TDD seams

These seams are recommendations. The implementation agent must present and confirm the actual seam map before writing tests.

- Public HTTP route and browser-visible UI
- Public service/API boundary for persistent state and permissions

## Feature-specific implementation notes

- The corpus describes this capability at product level. Use live Wikidot evidence to resolve any implementation detail the snapshot does not define.

### Wikijump reserved role-name contract

This subsection is a Wikijump platform addition, not a claim about live Wikidot behavior. Custom role names are validated as namespace integrity, separately from administrator-configured content filters. Validation applies Unicode NFKC, then Unicode lowercase mapping, trims leading and trailing Unicode whitespace, and collapses each interior Unicode whitespace run to one ASCII hyphen. Because the reserved platform names are kebab-case, that final step makes whitespace word separators equivalent to the hyphen in names such as `page-author`; unrelated letters, additional words, underscores, punctuation, and homoglyphs without an NFKC compatibility mapping remain distinct. A user-created role name is reserved when its normalized form equals any `SystemRole` kebab-case name or one of `root`, `admin`, `moderator`, or `staff`.

`staff` is the platform-owned #2842 staff marker: a non-virtual assignable role with no permission rows of its own. The marker denotes staff status only; moderation, administrative, audit, filter-bypass, and platform-staff authority continue to come from explicit permissions or the built-in platform administrator identity, never from the marker name or membership in the marker role. Users are never migrated into or out of the marker automatically. In the seeded hierarchy `staff` sits below `member` because it designates a member population and the hierarchy must not give it authority beyond an ordinary member; Wikijump role permissions are direct rows rather than inherited grants, and the marker is provisioned with none. Runtime permission updates that would add any permission row to `staff` are rejected; platform migrations remain the only repair boundary.

Role creation and rename rejection uses the typed `RoleNameReserved` validation error rather than `FilterViolation`, does not route through the content-filter engine, and does not write filter-violation audit evidence. Administrator-configured regex filters do not apply to custom role names under this contract. A rename that would move an existing reserved-name role to another name, or move a non-reserved role into the reserved namespace, is rejected. Platform-owned seeding and provisioning may create the canonical built-in rows, and platform migrations may repair legacy collisions explicitly; runtime role mutations must not silently normalize or clean up collisions.

## Source inventory

- `~/src/Rokurolize/scp-wiki-translation/corpus/www/pages/features/source.wikidot.txt:106` through line 110 (supporting)

## Documentation-derived behavioral evidence

### features (supporting)

Source: `~/src/Rokurolize/scp-wiki-translation/corpus/www/pages/features/source.wikidot.txt:106` through line 110  
SHA-256 of complete source file: `2f543ffe5d97f77da4936b7ab95ac66493b1acedd2bea01d5b956735b1b9501c`

```wikidot
L0106 +++ ROLES AND PERMISSIONS
L0107 You can decide who can edit, rename, attach files, replace/delete files within your pages. Who can start new forum threads, add new posts, edit posts and much more. Open your Site totally by allowing anonymous edits or keep number of your editors under control.
L0108 
L0109 
L0110 
```
