# LoggedOut runtime module

`[[module LoggedOut]]` is a Wikijump-native body module implemented in Deepwell rather than FTML. FTML remains responsible for syntax primitives, but it cannot decide inclusion for this module because the decision depends on the actual viewing actor and on whether the output is being persisted as viewer-independent compiled HTML.

The expansion runs in Deepwell's runtime render pipeline after include resolution and before ListPages and FTML. Included body text remains wiki source and proceeds through the normal pipeline. Persisted compilation always omits the body; viewer-aware non-persisted renders include it only for an anonymous viewer. Direct and composed uses are classified as visibility-sensitive, so shared anonymous article output must not cache or reuse them across actors.

Malformed use is fail-closed. Argument-bearing or unclosed valid own-line invocations render the measured unknown-module error shape and suppress the candidate body. Literal regions and non-line-start uses remain outside the scanner. Nested module openers participate in closer balancing, nested `LoggedOut` use is recursive, and expansion is bounded at 64 modules and depth 8.

The generated editor catalog remains FTML-derived and is not changed for this native module. The resulting completion gap is a documented limitation, not a hidden workaround.
