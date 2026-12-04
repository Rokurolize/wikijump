# Compatibility evidence

## Authority ladder

Use cheapest authority sufficient for acceptance: provenance-backed retained evidence or corpus; anonymous/read-only live behavior; authenticated read-only behavior; run-owned mutation. Before sandbox creation, try anonymous `edit/PagePreviewModule`, `list/ListPagesModule`, or an existing public page if sufficient. Local Wikijump output proves implementation, not Wikidot; genuinely external blockers stay blocked.

Narrow a compatibility rule only after at least 2 positive and 2 negative observations varying generalized property. Byte-exact pages, page-specific conjunctions, and normalizations erasing differences are not general evidence.

Treat security-sensitive output as parity first: reproduce evidenced Wikidot behavior, however obsolete/weak; put discretionary hardening at deployment/network/privilege/isolation boundaries when possible. Diverge only when matching violates an explicit Wikijump deployment boundary or creates materially greater capability; record evidence, reason, and containment. Wikijump-only vulnerabilities are ordinary defects.

## External response cache

External acquisition is cache-first and fail-closed. Reuse identity-bound retained responses; on a genuine miss, write the durable acquisition barrier, fetch once, seal the complete response before completing the routed request, and never guess or refetch after a process failure. Replay exact request variants, including method, range, conditional headers, and named `Vary` bindings. Never put credential-bearing traffic in the shared URL cache, never retain `Set-Cookie`, and never evict persistent evidence under capacity pressure.

Historical `Vary: *` and incomplete legacy `Vary` evidence blocks later proof attempts fail-closed; acquire only the exact anonymous variant needed. Retained `304` exchanges are evidence, not standalone fresh-browser representations. Ordinary regression and CI never perform live acquisition; accepted behavior becomes frozen fixtures or repository-owned replay.

Browser parity binds the retained browser executable identity when exact identity matters. Pass the maintained response-cache directory and identity explicitly; unexpected external requests are configuration defects until proven otherwise.

## Browser and file routing

Keep candidate and standing file-routing authorities separate. Candidate helpers may use a non-443 files port; standing owns normal port-443 host routing. Use the maintained comparison contract because changed selectors or normalization define a different test. Browser-visible compatibility includes intermediate paints, focus, repeated clicks, navigation, reload, and cleanup, not only a settled DOM screenshot.

## Authenticated Wikidot probes

Use `wikidot-sandbox-access` and `wikidot-py-operations` before authenticated work. Keep credentials and session material in process memory or restrictive private task-owned files; records carry redacted request shape, actor role, site, result, and cleanup, never secrets. Real EN/JP Wikidot sites remain read-only. Writes require explicit authorization and a run-owned sandbox.

A `wikidot.py` AMC session cookie and a browser page-login cookie are separate boundaries. Observe the live UI before choosing selectors. Static Wikidot JavaScript may establish module/action/field names, but cannot prove paid behavior or mutation success.

## Run-owned mutation authority

Use one disposable, task-owned Wikidot site when a shared sandbox cannot safely roll back required mutations. Define rollback before every write, mark run-owned state, batch causal cases, verify terminal cleanup, and use a fresh disposable actor or site when a terminal record cannot be removed.

Internal membership invitations and email invitation tokens are different contracts; do not use one to prove the other.

## Paid and external-provider boundaries

When free Site Manager exposure ends at an Upgrade/Pro boundary, record that exact boundary. Static JavaScript can guide future acquisition but does not prove paid server behavior. For mail delivery, external providers, private domains, or capabilities without a controlled sink/account, prove the locally observable boundary, identify the missing authority, and keep the row actionable rather than PASS.
