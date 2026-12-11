# Privacy-Respecting Alternatives to Google Analytics

Framerail supports evaluating and configuring privacy-respecting analytics providers alongside legacy Google Analytics through `framerail/src/lib/analytics-providers.ts`.

## Evaluated Alternatives

- **Umami**: Self-hostable, cookieless analytics with built-in Do Not Track (`data-do-not-track="true"`), domain scoping (`data-domains`), and public shareable dashboards (`publicShareUrl`) for transparent site statistics.
- **Rybbit**: Lightweight cookieless web analytics with simple script integration (`data-site-id`) and self-hosting support.
- **Google Analytics**: Retained only for Wikidot compatibility on sites that explicitly enable it; requires third-party cookies and cannot expose cookieless public dashboards without extra tooling.

## Recommendation

Umami is the primary privacy-respecting alternative for Wikijump sites that want transparent public statistics without cookies or third-party tracking, with Rybbit supported as a secondary cookieless option.
