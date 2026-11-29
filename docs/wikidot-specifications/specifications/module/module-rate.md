# Rate Module

- Feature ID: `module-rate`
- Category: `module`
- Documentation status: `documented`
- Specification source: frozen local Wikidot documentation corpus
- Behavioral authority: documentation-derived; live Wikidot wins if tested behavior conflicts

## Purpose

Implement the `Rate` module interface, attributes, defaults, selection or side-effect behavior, templates, output, and documented limitations.

## Implementation contract

- The module dispatcher MUST recognize every documented module name and compatibility alias.
- The evaluator MUST implement documented attributes, aliases, defaults, limits, selection rules, permissions, side effects, and URL behavior.
- The renderer MUST implement documented templates, variables, wrappers, generated links, empty states, and interactive behavior.

Every explicit default, accepted value, rejected value, alias, limit, interaction, output form, URL form, permission rule, and stated limitation in the evidence below is part of this specification. Examples are conformance fixtures. Text that merely describes the documentation site or presents a live demo is informative rather than normative.

If the documentation is silent or contradictory, the implementation MUST fail closed or preserve the existing literal behavior until a live Wikidot experiment supplies a stable expectation. The spec and catalog must then be updated with that evidence.

## Live-Wikidot behavioral corrections

The observations in this section are normative and override conflicting or
incomplete documentation-derived evidence below.

### Rate consumes paired bodies and five-star variables follow live widget semantics

- Observation ID: `rate-module-live-stars-and-body-semantics`
- Classification: `documentation-correction`
- Observed at: `2026-07-29`
- Analysis: The Rate module documentation says five-star bodies may use rating, vote-count, percent, and decimal variables, but does not specify exact DOM, non-star handling of paired bodies, or client-side star initialization. Controlled run-owned sandbox pages show that a paired Rate body is consumed in plus/minus mode and rendered only in five-star mode. Live Wikidot also contradicts the documented %%rating_decimal%% variable: it remains literal in the tested five-star body before any vote and after a four-star vote.

Normative behavior:

- A paired [[module Rate]]...[[/module]] occurrence consumes the body and closing marker.
- In plus/minus mode, the paired body is not rendered; live output is the standard div.page-rate-widget-box with rate-points, rateup, ratedown, and cancel controls.
- In five-star mode, the module renders div.page-rate-widget containing div.page-rate-widget-start with data-rating set to the current displayed rating.
- In five-star mode, non-empty body text is rendered in div.page-rate-widget-start-text after the star placeholder div.
- In a five-star body, %%rating%% renders span.page-rate-widget-start-text-rating containing the current displayed rating.
- In a five-star body, %%rating_votes%% renders span.page-rate-widget-start-text-rating-votes containing the vote count.
- In a five-star body, %%rating_percent%% renders span.page-rate-widget-start-text-rating-percent containing the current displayed rating multiplied by 20, with no percent sign.
- Despite the frozen documentation, %%rating_decimal%% remains literal in the tested five-star Rate body.
- After live Wikidot's browser runtime initializes a five-star widget for a voting user, div.page-rate-widget-start is populated with jquery-raty star images and a hidden score input while retaining the same text-variable spans.

Evidence:

- `install/local/wikidot-verification/artifacts/rate-module-live-stars-and-body.json` (SHA-256 `f04bdb74ca677d638d46dcfdbb6e5e05df72bcd85fcd3fb2f00879e8b4a3d130`), cases: `rate-star-body-zero-and-after-vote`, `rate-plusminus-body-consumed`

### Who-Rated roster lists every individual voter and equals the aggregate score

- Observation ID: `pagerate-who-rated-roster-complete-20261024`
- Classification: `documentation-omission`
- Observed at: `2026-10-24`
- Analysis: Anonymous wikidot.py page.votes reads of the public scp-wiki pages scp-9506 and scp-3352 return one vote row per individual voter (486 and 638 rows). Positive votes minus negative votes equals the page's displayed rating in both cases (475-11=464 and 628-10=618). The aggregate therefore derives from the individual vote rows, and a roster cannot be reconstructed from the aggregate alone.

Normative behavior:

- The Who-Rated roster lists one entry per individual voter with the voter's +1 or -1 value.
- For each page, the sum of voter values equals the page rating shown to readers.
- Deleted or placeholder voter accounts remain roster entries with their vote value.

Evidence:

- `install/local/wikidot-verification/artifacts/votes-scp-9506.json` (SHA-256 `79fd94f17bd78f34435c9517a6a9631aeacc8f5bf7ad76716a00295e709b6c0b`), cases: `scp-9506-who-rated`
- `install/local/wikidot-verification/artifacts/votes-scp-3352.json` (SHA-256 `90799760c6c3151e2d972923d9fa68ab54a6a3344f775a1a0efbe4ae0b510ba9`), cases: `scp-3352-who-rated`


## Wikijump-native rating-disabled presentation

- Classification: `native-display-improvement`
- Analysis: Upstream issue WJ-437 / fork issue #3073 requests an explicit state when page rating is disabled, but the exact upstream DOM and copy cannot be determined from the retained ticket images. This section therefore records a Wikijump-native presentation contract rather than live-Wikidot compatibility evidence.

When the source expands to one or more Rate widgets and the effective page or category rating setting disables rating, the page view MUST replace each generated point or five-star widget with this DOM shape, localized through the `wiki-page-module-rate-disabled` Fluent message:

```html
<div class="page-rate-widget-box page-rate-widget-disabled"><span class="rate-points">Rating is disabled for this page.</span></div>
```

The disabled state MUST NOT contain the score, vote or cancel controls, star initialization markup, inline PageRateWidgetModule handlers, or a browser vote-action registry. When rating is enabled, the existing point and five-star widget output is unchanged. This native contract does not alter vote recording, score computation, rating permission checks, or rating settings.

## Suggested public TDD seams

These seams are recommendations. The implementation agent must present and confirm the actual seam map before writing tests.

- Saved-page or preview rendering through Deepwell's public page-view interface
- Framerail HTTP/browser boundary when the module is interactive or URL-driven

## Feature-specific implementation notes

- Module names and attribute names are compatibility-sensitive and must not be modernized.
- Examples are acceptance-test inputs, not permission to infer behavior beyond the documented case.

## Source inventory

- `~/src/Rokurolize/scp-wiki-translation/corpus/www/pages/doc-modules:rate-module/source.wikidot.txt:1` through line 42 (canonical)

## Documentation-derived behavioral evidence

### doc-modules:rate-module (canonical)

Source: `~/src/Rokurolize/scp-wiki-translation/corpus/www/pages/doc-modules:rate-module/source.wikidot.txt:1` through line 42  
SHA-256 of complete source file: `de1cfd1840b15431b1c8c69f65bbcfd7ee4e084981e2a2ee710e5f1d59815f4c`

```wikidot
L0001 ++ Description
L0002 
L0003 Displays a widget used to rate pages. Page rating must be enabled in the Site Manager.
L0004 
L0005 ++ Attributes
L0006 
L0007 No attributes required.
L0008 
L0009 ++ Examples
L0010 
L0011 [[code]]
L0012 [[module Rate]]
L0013 [[/code]]
L0014 
L0015 results in:
L0016 
L0017 [[module Rate]] 
L0018 
L0019 or displays five-stars rating mode depending on the setting in Site Manager -> Page Ratings -> Type
L0020 
L0021 You can use certain variables when using 5-star type:
L0022 
L0023 ||~ Variable ||~ Description ||
L0024 || %%rating%% || Displays rating number value ||
L0025 || %%rating_votes%% || Displays number of votes ||
L0026 || %%rating_percent%% || Displays overall average rating in percent (without the '%' character) ||
L0027 || %%rating_decimal%% || Displays decimal value of 5-star rating (e.g. 4.7) ||
L0028 
L0029 For example:
L0030 [[code]]
L0031 [[module Rate]]
L0032 Average Rating %%rating%% from %%rating_votes%% votes
L0033 [[/module]]
L0034 [[/code]]
L0035 
L0036 To make this centered use:
L0037 
L0038 [[code]]
L0039 [[=]]
L0040 [[module Rate]]
L0041 [[/=]]
L0042 [[/code]]
```
