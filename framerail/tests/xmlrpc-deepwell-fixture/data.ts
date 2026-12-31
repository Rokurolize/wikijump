export type PageDetails = {
  compiled_html?: boolean
  wikitext?: boolean
}

export type FixturePage = {
  compiled_body_html: string
  compiled_body_styles?: string[]
  creator_display_name?: string | null
  creator_user_id: number
  from_wikidot?: boolean
  page_created_at: string
  page_id: number
  page_revision_count: number
  page_updated_at: string | null
  page_lock_status?: {
    lock_present: boolean
    can_edit: boolean
    lock_type: string | null
    reason: string
    expires_at: string | null
  }
  rating?: number
  redirect_page?: string | null
  revision_created_at: string
  revision_id: number
  revision_user_id: number
  slug: string
  tags: string[]
  theme_builtin_id?: number | null
  theme_custom_css?: string | null
  theme_external_url?: string | null
  theme_kind?: "inherit" | "built_in" | "external" | "custom"
  title: string
  updater_display_name?: string | null
  wikitext: string
  wikidot_snapshot?: {
    source_site: string
    source_revision_count: number
    source_updated_at: string
    imported_rating: number
    comments: number
  }
}

export type FixtureForumPost = {
  content: string
  created_at: string
  created_by: string
  html: string
  id: number
  reply_to: number | null
  title: string
}

const wikijumpCodeLineNumbers = (code: string) => {
  const lines = code.split("\n")
  if (code.endsWith("\n")) lines.pop()
  return lines.map((_, index) => index + 1).join("\n")
}

const wikijumpCodePanel = (
  language: string,
  code: string,
  {
    index,
    showLines = true,
    showLink = true
  }: { index: number; showLines?: boolean; showLink?: boolean }
) =>
  [
    `<wj-code class="wj-code wj-language-${language}">`,
    '<div class="wj-code-panel">',
    '<wj-code-copy type="button" class="wj-code-copy" title="Copy code">',
    '<svg class="wj-sprite sprite-wj-clipboard" viewBox="0 0 24 24"><use href="/files--static/media/ui.svg#wj-clipboard"></use></svg>',
    '<svg class="wj-sprite sprite-wj-clipboard-success" viewBox="0 0 24 24"><use href="/files--static/media/ui.svg#wj-clipboard-success"></use></svg>',
    "</wj-code-copy>",
    `<span class="wj-code-language">${language}</span>`,
    showLink ? `<a class="wj-code-link" href="/code/${index}">/code/${index}</a>` : "",
    "</div>",
    `<pre>${showLines ? `<wj-code-lines class="wj-code-lines" aria-hidden="true">${wikijumpCodeLineNumbers(code)}</wj-code-lines>` : ""}<code>${code}</code></pre>`,
    "</wj-code>"
  ].join("")

const wikijumpWikitextCodeSource =
  "[[div class=&quot;panel&quot;]]\n+ Heading **bold**\n[[/div]]"

export const pages: Record<string, FixturePage> = {
  main: {
    page_id: 3000001,
    revision_id: 9000001,
    page_created_at: "2008-07-19T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2008-07-19T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Main",
    slug: "main",
    tags: [],
    rating: 0,
    wikitext: "Main",
    compiled_body_html: "<p>Main</p>"
  },
  "new-site": {
    page_id: 30002052,
    revision_id: 90002052,
    page_created_at: "2026-10-19T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-10-19T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "New site",
    slug: "new-site",
    tags: [],
    rating: 0,
    wikitext: "[[module NewSite]]",
    compiled_body_html: [
      '<div id="new-site-box"><span>Get your new Wikidot site</span>',
      '<form id="new-site-form" method="post" action="?/newSite">',
      '<label>Title<input type="text" name="name" required></label>',
      '<label>Tagline<input type="text" name="subtitle"></label>',
      '<label>Web address<input type="text" name="unixname" required></label>',
      '<label>Language<select name="language"><option value="en" selected>English</option></select></label>',
      '<label><input type="radio" name="template" value="default" checked> Standard wiki</label>',
      '<label><input type="radio" name="privacy" value="open" checked> Open</label>',
      '<label><input type="checkbox" name="tos" value="1" required> I accept the Terms of Service</label>',
      '<button type="submit">Create site</button>',
      "</form></div>"
    ].join("")
  },
  "data-form-date-options-flow:example": {
    page_id: 3000400,
    revision_id: 9000400,
    page_created_at: "2026-08-16T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-16T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Data Form Date Options",
    slug: "data-form-date-options-flow:example",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      "date-primary: 1411099200\ndate-secondary: 1418360400\nalt-date: 12/11/2014",
    compiled_body_html: "<p>Data form date options fixture.</p>"
  },
  "scp-173": {
    page_id: 3000173,
    revision_id: 9000173,
    page_created_at: "2008-07-26T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 3,
    revision_created_at: "2008-07-26T00:00:00Z",
    revision_user_id: 456,
    creator_user_id: 123,
    title: "SCP-173",
    slug: "scp-173",
    tags: ["scp", "euclid"],
    rating: 173,
    wikitext: "**Item #:** SCP-173",
    compiled_body_html: "<p><strong>Item #:</strong> SCP-173</p>"
  },
  "vote-pane-wikijump-probe": {
    page_id: 30002178,
    revision_id: 90002178,
    page_created_at: "2026-10-10T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-10-10T00:00:00Z",
    revision_user_id: 456,
    creator_user_id: 456,
    title: "Vote pane fixture",
    slug: "vote-pane-wikijump-probe",
    tags: [],
    rating: 0,
    wikitext: "Vote pane fixture",
    compiled_body_html: "<p>Vote pane fixture.</p>"
  },
  "scp-173-parent": {
    page_id: 3000172,
    revision_id: 9000172,
    page_created_at: "2008-07-25T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2008-07-25T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "SCP Foundation",
    slug: "scp-173-parent",
    tags: ["hub"],
    rating: 1,
    wikitext: "Parent",
    compiled_body_html: "<p>Parent</p>"
  },
  "private-page": {
    page_id: 3000199,
    revision_id: 9000199,
    page_created_at: "2026-07-01T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-01T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Private Page",
    slug: "private-page",
    tags: ["private"],
    rating: 0,
    wikitext: "Private page body marker.",
    compiled_body_html: "<p>Private page body marker.</p>"
  },
  "public-child-private-parent": {
    page_id: 3000197,
    revision_id: 9000197,
    page_created_at: "2026-07-02T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-02T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Public Child",
    slug: "public-child-private-parent",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Public child body marker.",
    compiled_body_html: "<p>Public child body marker.</p>"
  },
  "ambiguous-parent-child": {
    page_id: 3000196,
    revision_id: 9000196,
    page_created_at: "2026-07-03T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-03T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Ambiguous Parent Child",
    slug: "ambiguous-parent-child",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Ambiguous parent child body marker.",
    compiled_body_html: "<p>Ambiguous parent child body marker.</p>"
  },
  "page-tree-public-child": {
    page_id: 3000700,
    revision_id: 9000700,
    page_created_at: "2026-11-01T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-01T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Public Tree Child",
    slug: "page-tree-public-child",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Public tree child body marker.",
    compiled_body_html: "<p>Public tree child body marker.</p>"
  },
  "fragment:page-tree-child": {
    page_id: 3000702,
    revision_id: 9000702,
    page_created_at: "2026-11-03T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-03T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Fragment Tree Child",
    slug: "fragment:page-tree-child",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Fragment tree child body marker.",
    compiled_body_html: "<p>Fragment tree child body marker.</p>"
  },
  "page-tree-private-child": {
    page_id: 3000701,
    revision_id: 9000701,
    page_created_at: "2026-11-02T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-02T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Private Tree Child",
    slug: "page-tree-private-child",
    tags: ["private"],
    rating: 0,
    wikitext: "Private tree child body marker.",
    compiled_body_html: "<p>Private tree child body marker.</p>"
  },
  "xmlrpc-post-page": {
    page_id: 3000300,
    revision_id: 9000300,
    page_created_at: "2026-06-20T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-06-20T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "XML-RPC Post Page",
    slug: "xmlrpc-post-page",
    tags: ["fixture"],
    rating: 5,
    wikitext: "XML-RPC post fixture page.",
    compiled_body_html: "<p>XML-RPC post fixture page.</p>"
  },
  "theme:yossistyle": {
    page_id: 3000310,
    revision_id: 9000310,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "YOSSISTYLE",
    slug: "theme:yossistyle",
    tags: ["theme"],
    rating: 0,
    wikitext:
      "[[module CSS]]\n#header h2 span { margin-left: 1px; }\n[[/module]]\nXML-RPC theme body marker.",
    compiled_body_html: "<p>XML-RPC theme body marker.</p>",
    compiled_body_styles: [
      "body { font-family: verdana, arial, helvetica, sans-serif; font-size: 0.8em; }",
      "#header h2 span { margin-left: 1px; }"
    ]
  },
  "theme:wikidot-default": {
    page_id: 3000311,
    revision_id: 9000311,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Vendored Wikidot Default",
    slug: "theme:wikidot-default",
    tags: ["theme"],
    rating: 0,
    wikitext: "Vendored shell typography body marker.",
    compiled_body_html: "<p>Vendored shell typography body marker.</p>"
  },
  "theme:content-scaled": {
    page_id: 3000312,
    revision_id: 9000312,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Content Scaled Theme",
    slug: "theme:content-scaled",
    tags: ["theme"],
    rating: 0,
    wikitext:
      "[[module CSS]]\n#page-content { font-size: 0.9em; }\n[[/module]]\nContent-scaled typography body marker.",
    compiled_body_html: "<p>Content-scaled typography body marker.</p>",
    compiled_body_styles: ["#page-content { font-size: 0.9em; }"]
  },
  "wikidot-login-probe": {
    page_id: 3000395,
    revision_id: 9000395,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    from_wikidot: true,
    title: "Login probe",
    slug: "wikidot-login-probe",
    tags: [],
    rating: 0,
    wikitext: "Imported layout login probe marker.",
    compiled_body_html: "<p>Imported layout login probe marker.</p>"
  },
  "lock-status-probe": {
    page_id: 3000397,
    revision_id: 9000397,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    from_wikidot: true,
    title: "Lock status probe",
    slug: "lock-status-probe",
    tags: [],
    rating: 0,
    wikitext: "Persistent lock display probe marker.",
    compiled_body_html: "<p>Persistent lock display probe marker.</p>",
    page_lock_status: {
      lock_present: true,
      can_edit: false,
      lock_type: "permission-only",
      reason: "Fixture moderation hold for display test.",
      expires_at: null
    }
  },
  "lock-status-bypass-probe": {
    page_id: 3000398,
    revision_id: 9000398,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Lock status bypass probe",
    slug: "lock-status-bypass-probe",
    tags: [],
    rating: 0,
    wikitext: "Persistent lock bypass display probe marker.",
    compiled_body_html: "<p>Persistent lock bypass display probe marker.</p>",
    page_lock_status: {
      lock_present: true,
      can_edit: true,
      lock_type: "author-or-permission-only",
      reason: "Fixture author-edit lock for display test.",
      expires_at: null
    }
  },
  "wikidot-discussion-probe": {
    page_id: 3000396,
    revision_id: 9000396,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    from_wikidot: true,
    title: "Discussion action probe",
    slug: "wikidot-discussion-probe",
    tags: [],
    rating: 0,
    wikitext: "Imported discussion action probe marker.",
    compiled_body_html: "<p>Imported discussion action probe marker.</p>",
    wikidot_snapshot: {
      source_site: "scp-wiki",
      source_revision_count: 1,
      source_updated_at: "2026-07-13T00:00:00Z",
      imported_rating: 0,
      comments: 2
    }
  },
  "wikidot-tabview": {
    page_id: 3000320,
    revision_id: 9000320,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Tabview",
    slug: "wikidot-tabview",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      "[[tabview]]\n[[tab First]]First panel[[/tab]]\n[[tab Second]]Second panel[[/tab]]\n[[/tabview]]",
    compiled_body_html:
      '<script type="text/javascript" src="http://d3g0gp89917ko0.cloudfront.net/v--7690939296dc/common--javascript/yahooui/tabview-min.js"></script>\n<div id="wiki-tabview-0123456789abcdef0123456789abcdef" class="yui-navset"><ul class="yui-nav"><li class="selected"><a href="javascript:;"><em>First</em></a></li><li><a href="javascript:;"><em>Second</em></a></li></ul><div class="yui-content"><div id="wiki-tab-0-0" style="display: block;"><p>First panel</p></div><div id="wiki-tab-0-1" style="display: none;"><p>Second panel</p></div></div></div>'
  },
  "wikidot-toc": {
    page_id: 3000321,
    revision_id: 9000321,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Table of Contents",
    slug: "wikidot-toc",
    tags: ["fixture"],
    rating: 0,
    wikitext: "+ First heading\n+ Second heading\n\n[[toc]]\n[[f>toc]]",
    compiled_body_html:
      '<h1 id="toc0"><span>First heading</span></h1><h1 id="toc1"><span>Second heading</span></h1><table style="margin:0; padding:0"><tr><td style="margin:0; padding:0"><div id="toc"><div id="toc-action-bar"><a href="javascript:;" onclick="WIKIDOT.page.listeners.foldToc(event)">Fold</a><a style="display: none" href="javascript:;" onclick="WIKIDOT.page.listeners.unfoldToc(event)">Unfold</a></div><div class="title">Table of Contents</div><div id="toc-list"><div style="margin-left: 1em;"><a href="#toc0">First heading</a></div><div style="margin-left: 1em;"><a href="#toc1">Second heading</a></div></div></div></td></tr></table><div id="toc" class="floatright"><div id="toc-action-bar"><a href="javascript:;" onclick="WIKIDOT.page.listeners.foldToc(event)">Fold</a><a style="display: none" href="javascript:;" onclick="WIKIDOT.page.listeners.unfoldToc(event)">Unfold</a></div><div class="title">Table of Contents</div><div id="toc-list"><div style="margin-left: 1em;"><a href="#toc0">First heading</a></div><div style="margin-left: 1em;"><a href="#toc1">Second heading</a></div></div></div>'
  },
  "wikidot-footnotes": {
    page_id: 3000326,
    revision_id: 9000326,
    page_created_at: "2026-07-13T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-13T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Footnotes",
    slug: "wikidot-footnotes",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      "Reference one.[[footnote]]Note one.[[/footnote]] Reference two.[[footnote]]Note two.[[/footnote]]\n\n[[footnoteblock]]",
    compiled_body_html:
      '<p>Reference one.<sup class="footnoteref"><a id="footnoteref-1" href="javascript:;" class="footnoteref" onclick="WIKIDOT.page.utils.scrollToReference(\'footnote-1\')">1</a></sup> Reference two.<sup class="footnoteref"><a id="footnoteref-2" href="javascript:;" class="footnoteref" onclick="WIKIDOT.page.utils.scrollToReference(\'footnote-2\')">2</a></sup></p><div class="footnotes-footer"><div class="footnote-footer" id="footnote-1"><a href="javascript:;" onclick="WIKIDOT.page.utils.scrollToReference(\'footnoteref-1\')">1</a>. Note one.</div><div class="footnote-footer" id="footnote-2"><a href="javascript:;" onclick="WIKIDOT.page.utils.scrollToReference(\'footnoteref-2\')">2</a>. Note two.</div></div><div style="height: 1200px"></div><a id="ordinary-javascript-link" href="javascript:;" onclick="window.__unexpectedFootnoteAction = true">unrelated</a>'
  },
  "search:all": {
    page_id: 3000325,
    revision_id: 9000325,
    page_created_at: "2026-08-09T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-09T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Search All",
    slug: "search:all",
    tags: ["fixture"],
    rating: 0,
    wikitext: "[[module SearchAll]]",
    compiled_body_html:
      '<div class="search-box"><div class="query-area"><form action="dummy" id="search-form-all"><div><input class="text" type="text" size="30" name="query" id="search-form-all-input" value="" aria-label="Search all Wikis"><input class="button" type="submit" value="Search"></div><div style="margin-top:5px;"><input id="search-all-pf" class="radio" type="radio" name="area" value="pf" checked="checked"><label for="search-all-pf">pages and forums</label><input id="search-all-p" class="radio" type="radio" name="area" value="p"><label for="search-all-p">pages only</label><input id="search-all-f" class="radio" type="radio" name="area" value="f"><label for="search-all-f">forums only</label></div></form></div><div class="search-results"></div></div>'
  },
  "platform:search": {
    page_id: 3000327,
    revision_id: 9000327,
    page_created_at: "2026-08-09T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-09T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikijump: Search all sites",
    slug: "platform:search",
    tags: ["fixture"],
    rating: 0,
    wikitext: "[[module SearchAll]]",
    compiled_body_html:
      '<div class="search-box"><div class="query-area"><form action="dummy" id="search-form-all"><div><input class="text" type="text" size="30" name="query" id="search-form-all-input" value="" aria-label="Search all Wikis"><input class="button" type="submit" value="Search"></div><div style="margin-top:5px;"><input id="search-all-pf" class="radio" type="radio" name="area" value="pf" checked="checked"><label for="search-all-pf">pages and forums</label><input id="search-all-p" class="radio" type="radio" name="area" value="p"><label for="search-all-p">pages only</label><input id="search-all-f" class="radio" type="radio" name="area" value="f"><label for="search-all-f">forums only</label></div></form></div><div class="search-results"></div></div>'
  },
  "search:site": {
    page_id: 3000326,
    revision_id: 9000326,
    page_created_at: "2026-08-09T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-09T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Search",
    slug: "search:site",
    tags: ["fixture"],
    rating: 0,
    wikitext: "[[module Search]]",
    compiled_body_html:
      '<div class="error-block">Search is temporarily unavailable, we are working to bring it online!</div>'
  },
  "wikidot-collapsible": {
    page_id: 3000330,
    revision_id: 9000330,
    page_created_at: "2026-07-22T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-22T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Collapsible",
    slug: "wikidot-collapsible",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      '[[collapsible show="+ Show" hide="- Hide" hideLocation="both"]]Folded body[[/collapsible]]\n[[collapsible folded="no" show="+ Open" hide="- Close"]]Open body[[/collapsible]]',
    compiled_body_html:
      '<div id="folded-collapsible" class="collapsible-block"><div class="collapsible-block-folded"><a class="collapsible-block-link" href="javascript:;">+&nbsp;Show</a></div><div class="collapsible-block-unfolded" style="display:none"><div class="collapsible-block-unfolded-link"><a class="collapsible-block-link" href="javascript:;">-&nbsp;Hide</a></div><div class="collapsible-block-content"><p>Folded body</p></div><div class="collapsible-block-unfolded-link"><a class="collapsible-block-link" href="javascript:;">-&nbsp;Hide</a></div></div></div><div id="open-collapsible" class="collapsible-block"><div class="collapsible-block-folded" style="display:none"><a class="collapsible-block-link" href="javascript:;">+&nbsp;Open</a></div><div class="collapsible-block-unfolded"><div class="collapsible-block-unfolded-link"><a class="collapsible-block-link" href="javascript:;">-&nbsp;Close</a></div><div class="collapsible-block-content"><p>Open body</p></div></div></div><details id="native-collapsible"><summary>Native summary</summary><p>Native body</p></details>'
  },
  "wikidot-code-highlighting": {
    page_id: 3000350,
    revision_id: 9000350,
    page_created_at: "2026-07-23T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-23T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Code Highlighting",
    slug: "wikidot-code-highlighting",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      '[[code type="css" lines="no" link="no"]]\n#header h2 span { color: red; }\n[[/code]]',
    compiled_body_html:
      '<div class="code" data-wj-language="css"><pre><code>#header h2 span { color: red; }</code></pre></div>'
  },
  "wikijump-code-highlighting": {
    page_id: 3000352,
    revision_id: 9000352,
    page_created_at: "2026-11-27T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-27T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikijump Code Highlighting",
    slug: "wikijump-code-highlighting",
    tags: ["fixture"],
    rating: 0,
    wikitext: [
      '[[code type="wikitext"]]',
      '[[div class="panel"]]',
      "+ Heading **bold**",
      "[[/div]]",
      "[[/code]]",
      '[[code type="wikijump"]]',
      '[[div class="panel"]]',
      "+ Heading **bold**",
      "[[/div]]",
      "[[/code]]",
      '[[code type="wikidot"]]',
      '[[div class="panel"]]',
      "+ Heading **bold**",
      "[[/div]]",
      "[[/code]]",
      '[[code type="css"]]',
      ".panel { color: red; }",
      "[[/code]]",
      '[[code type="rust" lines="no" link="no"]]',
      "fn main() {}",
      "[[/code]]"
    ].join("\n"),
    compiled_body_html: [
      wikijumpCodePanel("wikitext", wikijumpWikitextCodeSource, { index: 1 }),
      wikijumpCodePanel("wikijump", wikijumpWikitextCodeSource, { index: 2 }),
      wikijumpCodePanel("wikidot", wikijumpWikitextCodeSource, { index: 3 }),
      wikijumpCodePanel("css", ".panel { color: red; }", { index: 4 }),
      wikijumpCodePanel("rust", "fn main() {}", {
        index: 5,
        showLines: false,
        showLink: false
      })
    ].join("")
  },
  "wikidot-code-math": {
    page_id: 3000355,
    revision_id: 9000355,
    page_created_at: "2026-08-05T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-05T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Code and Math",
    slug: "wikidot-code-math",
    tags: ["fixture"],
    rating: 0,
    wikitext: String.raw`[[code language="rust"]]
fn main() { println!("oracle"); }
[[/code]]
[[math]]
x^2 + y^2 = z^2
[[/math]]
Before [[$ \alpha + \beta = \frac{1}{2} $]] after.`,
    compiled_body_html: String.raw`<div class="code"><pre><code>fn main() { println!(&quot;oracle&quot;); }</code></pre></div><br>
<span class="equation-number">(1)</span>
<div class="math-equation" id="equation-1">\begin{equation} x^2 + y^2 = z^2 \end{equation}</div>
<p>Before <span class="math-inline">$\alpha + \beta = \frac{1}{2}$</span> after.</p>`
  },
  "wikidot-math-errors": {
    page_id: 3000357,
    revision_id: 9000357,
    page_created_at: "2026-12-29T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-12-29T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikidot Math Errors",
    slug: "wikidot-math-errors",
    tags: ["fixture"],
    rating: 0,
    wikitext: String.raw`[[math good]]
x^2 + y^2 = z^2
[[/math]]
[[math bad]]
x^2^3
[[/math]]
Good [[eref good]], bad [[eref bad]], missing [[eref none]], inline [[$ y^2^3 $]] and [[$ \undefinedcommand $]].`,
    compiled_body_html: String.raw`<span class="equation-number">(1)</span>
<div class="math-equation" id="equation-1">\begin{equation} x^2 + y^2 = z^2 \end{equation}</div>
<span class="equation-number">(2)</span>
<div class="math-equation" id="equation-2">\begin{equation} x^2^3 \end{equation}</div>
<p>Good <a class="eref" href="javascript:;" onclick="WIKIDOT.page.utils.scrollToReference('equation-1')">1</a>, bad <a class="eref" href="javascript:;" onclick="WIKIDOT.page.utils.scrollToReference('equation-2')">2</a>, missing <a class="eref" href="javascript:;" onclick="WIKIDOT.page.utils.scrollToReference('equation-')"></a>, inline <span class="math-inline">$y^2^3$</span> and <span class="math-inline">$\undefinedcommand$</span>.</p>`
  },
  "wikijump-math-copy": {
    page_id: 3000356,
    revision_id: 9000356,
    page_created_at: "2026-12-06T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-12-06T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikijump Math Copy",
    slug: "wikijump-math-copy",
    tags: ["fixture"],
    rating: 0,
    wikitext: String.raw`Prose before $$\\frac{1}{2}$$ prose after.

\[
\begin{aligned}
a &= b \\\\
c &= d
\end{aligned}
\]

Between blocks.

$$x^2 + y^2$$

Tail prose.`,
    compiled_body_html: String.raw`<p>Prose before <span class="wj-math wj-math-inline"><code class="wj-math-source wj-hidden" aria-hidden="true">\frac{1}{2}</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="inline"><mfrac><mn>1</mn><mn>2</mn></mfrac></math></wj-math-ml></span> prose after.</p><div class="wj-math wj-math-block" data-name="aligned"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>1<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">\begin{aligned}
a &amp;= b \\
c &amp;= d
\end{aligned}</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mi>a</mi><mo>=</mo><mi>b</mi></math></wj-math-ml></div><p>Between blocks.</p><div class="wj-math wj-math-block"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>2<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">x^2 + y^2</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><msup><mi>y</mi><mn>2</mn></msup></math></wj-math-ml></div><p>Tail prose.</p>`
  },
  "wikijump-math-layout": {
    page_id: 3000358,
    revision_id: 9000358,
    page_created_at: "2026-12-31T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-12-31T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Wikijump Math Layout",
    slug: "wikijump-math-layout",
    tags: ["fixture"],
    rating: 0,
    wikitext: String.raw`[[math type="align"]]
a + b &= c \\
x &= y + z + w
[[/math]]`,
    compiled_body_html: String.raw`<p>Before <span class="wj-math wj-math-inline"><code class="wj-math-source wj-hidden" aria-hidden="true">\frac{1}{2}</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="inline"><mfrac><mn>1</mn><mn>2</mn></mfrac></math></wj-math-ml></span> after <span class="wj-hidden" id="standalone-hidden">hidden text</span>.</p><div class="wj-math wj-math-block" data-name="align-two-col"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>1<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">a + b &amp;= c \\ x &amp;= y + z + w</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mtable columnalign="left"><mtr><mtd><mi>a</mi><mo>+</mo><mi>b</mi></mtd><mtd><mo>=</mo><mi>c</mi></mtd></mtr><mtr><mtd><mi>x</mi></mtd><mtd><mo>=</mo><mi>y</mi><mo>+</mo><mi>z</mi><mo>+</mo><mi>w</mi></mtd></mtr></mtable></math></wj-math-ml></div><div class="wj-math wj-math-block" data-name="align-long-lhs"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>2<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">a + b + c + d &amp;= 1 \\ x &amp;= 2</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mtable columnalign="left" class="ftml-math-align"><mtr><mtd class="ftml-math-align-cell"><mi>a</mi><mo>+</mo><mi>b</mi><mo>+</mo><mi>c</mi><mo>+</mo><mi>d</mi></mtd><mtd class="ftml-math-align-cell"><mo>=</mo><mn>1</mn></mtd></mtr><mtr><mtd class="ftml-math-align-cell"><mi>x</mi></mtd><mtd class="ftml-math-align-cell"><mo>=</mo><mn>2</mn></mtd></mtr></mtable></math></wj-math-ml></div><div class="wj-math wj-math-block" data-name="align-four-col"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>3<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">a + b &amp;= c &amp; d + e &amp;= f \\ x &amp;= y + z &amp; p &amp;= q</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mtable columnalign="left"><mtr><mtd><mi>a</mi><mo>+</mo><mi>b</mi></mtd><mtd><mo>=</mo><mi>c</mi></mtd><mtd><mi>d</mi><mo>+</mo><mi>e</mi></mtd><mtd><mo>=</mo><mi>f</mi></mtd></mtr><mtr><mtd><mi>x</mi></mtd><mtd><mo>=</mo><mi>y</mi><mo>+</mo><mi>z</mi></mtd><mtd><mi>p</mi></mtd><mtd><mo>=</mo><mi>q</mi></mtd></mtr></mtable></math></wj-math-ml></div><div class="wj-math wj-math-block" data-name="matrix"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>4<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">\begin{pmatrix} a + b &amp; c \\ x &amp; y + z + w \end{pmatrix}</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mrow><mo stretchy="true" form="prefix">(</mo><mtable><mtr><mtd><mi>a</mi><mo>+</mo><mi>b</mi></mtd><mtd><mi>c</mi></mtd></mtr><mtr><mtd><mi>x</mi></mtd><mtd><mi>y</mi><mo>+</mo><mi>z</mi><mo>+</mo><mi>w</mi></mtd></mtr></mtable><mo stretchy="true" form="postfix">)</mo></mrow></math></wj-math-ml></div><div class="wj-math wj-math-block" data-name="cases"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>5<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">\begin{cases} 0 &amp; \text{if } x &lt; 0 \\ x^2 + 1 &amp; \text{otherwise} \end{cases}</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mrow><mo stretchy="true" form="prefix">{</mo><mtable columnalign="left"><mtr><mtd><mn>0</mn></mtd><mtd><mtext>if </mtext><mi>x</mi><mo>&lt;</mo><mn>0</mn></mtd></mtr><mtr><mtd><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><mn>1</mn></mtd><mtd><mtext>otherwise</mtext></mtd></mtr></mtable><mo stretchy="true" form="postfix"></mo></mrow></math></wj-math-ml></div><div class="wj-math wj-math-block" data-name="cases-class"><span class="wj-equation-number"><span class="wj-equation-paren wj-equation-paren-open">(</span>6<span class="wj-equation-paren wj-equation-paren-close">)</span></span><code class="wj-math-source wj-hidden" aria-hidden="true">\begin{cases} 0 &amp; \text{if } x &lt; 0 \\ x^2 + 1 &amp; \text{otherwise} \end{cases}</code><wj-math-ml class="wj-math-ml"><math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mrow><mo stretchy="true" form="prefix">{</mo><mtable columnalign="left" class="ftml-math-align"><mtr><mtd class="ftml-math-align-cell"><mn>0</mn></mtd><mtd class="ftml-math-align-cell"><mtext>if </mtext><mi>x</mi><mo>&lt;</mo><mn>0</mn></mtd></mtr><mtr><mtd class="ftml-math-align-cell"><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><mn>1</mn></mtd><mtd class="ftml-math-align-cell"><mtext>otherwise</mtext></mtd></mtr></mtable><mo stretchy="true" form="postfix"></mo></mrow></math></wj-math-ml></div>`
  },
  "component:editor-codemirror-include": {
    page_id: 3000600,
    revision_id: 9000600,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor CodeMirror Include",
    slug: "component:editor-codemirror-include",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Included editor fixture text.",
    compiled_body_html: "<p>Included editor fixture text.</p>"
  },
  "editor-codemirror-probe": {
    page_id: 3000601,
    revision_id: 9000601,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor CodeMirror Probe",
    slug: "editor-codemirror-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: [
      "+ Editor fixture heading",
      "",
      "[[include component:editor-codemirror-include]]",
      "",
      "**Bold fixture** //italic fixture//",
      "",
      "[[[page-workflow-probe|Fixture link]]]",
      "",
      "[!-- hidden fixture comment --]",
      "",
      "%%title%% {$fixture_variable}"
    ].join("\n"),
    compiled_body_html: [
      "<h1>Editor fixture heading</h1>",
      "<p>Included editor fixture text.</p>",
      "<p><strong>Bold fixture</strong> <em>italic fixture</em></p>",
      "<p>[[[page-workflow-probe|Fixture link]]]</p>",
      "<p>%%title%% {$fixture_variable}</p>"
    ].join("\n")
  },
  "editor-save-redirect-probe": {
    page_id: 3000640,
    revision_id: 9000640,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor Save Redirect Probe",
    slug: "editor-save-redirect-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Ordinary redirect-save fixture text.",
    compiled_body_html: "<p>Ordinary redirect-save fixture text.</p>"
  },
  "editor-save-ordinary-probe": {
    page_id: 3000641,
    revision_id: 9000641,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor Save Ordinary Probe",
    slug: "editor-save-ordinary-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Ordinary save fixture text.",
    compiled_body_html: "<p>Ordinary save fixture text.</p>"
  },
  "editor-save-redirect-removal-probe": {
    page_id: 3000642,
    revision_id: 9000642,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor Save Redirect Removal Probe",
    slug: "editor-save-redirect-removal-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: '[[module Redirect destination="editor-save-ordinary-probe"]]',
    compiled_body_html:
      "<p>[[module Redirect destination=&quot;editor-save-ordinary-probe&quot;]]</p>"
  },
  "editor-live-preview-probe": {
    page_id: 3000602,
    revision_id: 9000602,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor Live Preview Probe",
    slug: "editor-live-preview-probe",
    tags: ["fixture", "live-preview-tag"],
    rating: 0,
    wikitext: [
      "+ Live preview fixture",
      "",
      "[[include component:editor-codemirror-include]]",
      "",
      "[[iftags +live-preview-tag]]Saved tag visible[[/iftags]]",
      "",
      "[[iftags -live-preview-tag]]Saved tag missing[[/iftags]]"
    ].join("\n"),
    compiled_body_html: [
      "<h1>Live preview fixture</h1>",
      "<p>Included editor fixture text.</p>",
      "<p>Saved tag visible</p>"
    ].join("\n")
  },
  "editor-codemirror-section-probe": {
    page_id: 3000610,
    revision_id: 9000610,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor CodeMirror Section Probe",
    slug: "editor-codemirror-section-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: [
      "Intro bytes áβ中 🚀",
      "",
      "+ Alpha section",
      "Alpha body **bold**.",
      "",
      "++ Child section",
      "Child body with [[[page-workflow-probe|a link]]].",
      "",
      "++ Second child",
      "Second child body.",
      "",
      "+ Beta section",
      "Beta body."
    ].join("\n"),
    compiled_body_html: [
      "<p>Intro bytes áβ中 🚀</p>",
      '<h1 id="toc0">Alpha section</h1>',
      "<p>Alpha body <strong>bold</strong>.</p>",
      '<h2 id="toc1">Child section</h2>',
      "<p>Child body with a link.</p>",
      '<h2 id="toc2">Second child</h2>',
      "<p>Second child body.</p>",
      '<h1 id="toc3">Beta section</h1>',
      "<p>Beta body.</p>"
    ].join("")
  },
  "editor-codemirror-append-probe": {
    page_id: 3000611,
    revision_id: 9000611,
    page_created_at: "2026-11-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Editor CodeMirror Append Probe",
    slug: "editor-codemirror-append-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Append base áβ中 🚀\nwith **bold** base.",
    compiled_body_html: "<p>Append base áβ中 🚀<br>with <strong>bold</strong> base.</p>"
  },
  "page-workflow-probe": {
    page_id: 3000340,
    revision_id: 9000340,
    page_created_at: "2026-07-23T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-23T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Page Workflow Probe",
    slug: "page-workflow-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Page workflow probe",
    compiled_body_html:
      '<p>Page workflow probe</p><a id="navigate-history-target" href="/scp-173" data-sveltekit-reload="off">Navigate to history target</a>'
  },
  "edit-section-permission-probe": {
    page_id: 3000500,
    revision_id: 9000500,
    page_created_at: "2026-10-10T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-10-10T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Edit Section Permission Probe",
    slug: "edit-section-permission-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "++ Permission probe section\nSection body.",
    compiled_body_html: '<h2 id="toc0">Permission probe section</h2><p>Section body.</p>'
  },
  "edit-section-nested-probe": {
    page_id: 3000501,
    revision_id: 9000501,
    page_created_at: "2026-10-10T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-10-10T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Edit Section Nested Probe",
    slug: "edit-section-nested-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "[[div]]\n++ Nested probe section\n\nNested body.\n[[/div]]",
    compiled_body_html:
      '<div><h2 id="toc0">Nested probe section</h2><p>Nested body.</p></div>'
  },
  "page-workflow-star-probe": {
    page_id: 3000341,
    revision_id: 9000341,
    page_created_at: "2026-07-23T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-23T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Page Workflow Star Probe",
    slug: "page-workflow-star-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Page workflow star probe",
    compiled_body_html: "<p>Page workflow star probe</p>"
  },
  "page-workflow-rating-probe": {
    page_id: 3000342,
    revision_id: 9000342,
    page_created_at: "2026-07-23T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-23T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Page Workflow Rating Probe",
    slug: "page-workflow-rating-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Page workflow rating probe",
    compiled_body_html: "<p>Page workflow rating probe</p>"
  },
  "authoring-history-probe": {
    page_id: 3000345,
    revision_id: 9000345,
    page_created_at: "2026-07-24T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 3,
    revision_created_at: "2026-07-24T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Authoring History Probe",
    slug: "authoring-history-probe",
    tags: ["fixture"],
    wikitext: "Authoring history probe",
    compiled_body_html:
      '<p>Authoring history probe</p><a id="navigate-history-target" href="/scp-173" data-sveltekit-reload="off">Navigate to history target</a>'
  },
  "page-source-include-probe": {
    page_id: 3000417,
    revision_id: 9000417,
    page_created_at: "2026-10-10T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-10-10T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Page Source Include Probe",
    slug: "page-source-include-probe",
    tags: ["fixture"],
    rating: 0,
    wikitext: [
      "[[include component:image-block",
      "|caption=fixture",
      "]]",
      "[[include component:image-block]]",
      " [[include component:spaced-literal]]",
      "[[include :scp-wiki:component:license-box]]",
      "@@[[include component:literal]]@@",
      '<img src=x onerror="alert(1)">'
    ].join("\n"),
    compiled_body_html: "<p>Page Source Include Probe</p>"
  },
  "component:image-block": {
    page_id: 3000418,
    revision_id: 9000418,
    page_created_at: "2026-10-10T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-10-10T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Image Block Component",
    slug: "component:image-block",
    tags: ["component"],
    rating: 0,
    wikitext: "Component target.",
    compiled_body_html: "<p>Component target.</p>"
  },
  "navigation-style-a": {
    page_id: 3000360,
    revision_id: 9000360,
    page_created_at: "2026-07-27T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-27T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Navigation Style A",
    slug: "navigation-style-a",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Navigation style A",
    compiled_body_html:
      '<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1&amp;css=.styleframe-a%7Bcolor%3Ared%7D"></iframe><a id="navigate-style-b" href="/navigation-style-b">Navigate to B</a>',
    compiled_body_styles: [".generated-style-a { color: red; }"]
  },
  "navigation-style-b": {
    page_id: 3000370,
    revision_id: 9000370,
    page_created_at: "2026-07-27T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-27T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Navigation Style B",
    slug: "navigation-style-b",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Navigation style B",
    compiled_body_html:
      '<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=2&amp;theme=%2Fnavigation-style-b-theme.css&amp;css=%23page-title%7Bdisplay%3Anone%7D"></iframe><a id="navigate-style-a" href="/navigation-style-a">Navigate to A</a>',
    compiled_body_styles: [
      ".generated-style-b-one { color: blue; }",
      ".generated-style-b-two { color: green; }"
    ]
  },
  "navigation-style-c": {
    page_id: 3000380,
    revision_id: 9000380,
    page_created_at: "2026-07-27T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-27T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Navigation Style C",
    slug: "navigation-style-c",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Navigation style C",
    compiled_body_html:
      '<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=3&amp;css=.styleframe-c%7Bcolor%3Apurple%7D"></iframe><a id="navigate-style-d" href="/navigation-style-d">Navigate to D</a>',
    compiled_body_styles: [
      ".generated-style-c-one { color: purple; }",
      ".generated-style-c-two { color: orange; }"
    ]
  },
  "navigation-style-d": {
    page_id: 3000390,
    revision_id: 9000390,
    page_created_at: "2026-07-27T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-27T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Navigation Style D",
    slug: "navigation-style-d",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Navigation style D",
    compiled_body_html:
      '<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=4&amp;css=.styleframe-d%7Bcolor%3Ablack%7D"></iframe>',
    compiled_body_styles: [".generated-style-d { color: black; }"]
  },
  "navigation-style-duplicate": {
    page_id: 3000398,
    revision_id: 9000398,
    page_created_at: "2026-08-12T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-12T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Navigation Style Duplicate",
    slug: "navigation-style-duplicate",
    tags: ["fixture"],
    rating: 0,
    wikitext: "Navigation style duplicate",
    compiled_body_html:
      '<iframe src="/-/wikidot-interwiki/styleFrame.html?priority=1&amp;theme=%2Fnavigation-style-duplicate-theme.css"></iframe><div id="cascade-probe">Cascade probe</div>',
    compiled_body_styles: [
      '@import url("/navigation-style-duplicate-theme.css"); #cascade-probe { color: rgb(0, 0, 255); }'
    ]
  },
  "listpages-spinner": {
    page_id: 3000510,
    revision_id: 9000510,
    page_created_at: "2026-11-09T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-09T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    from_wikidot: true,
    title: "ListPages Spinner",
    slug: "listpages-spinner",
    tags: ["fixture"],
    rating: 0,
    wikitext: '[[module ListPages category="*" perPage="1"]]%%title%%[[/module]]',
    compiled_body_html:
      '<div class="list-pages-box" data-lp-id="lp-9f2c1a4b3d5e6f708192a3b4" data-lp-key="p" data-lp-page="3000510" data-lp-route="listpages-spinner" data-lp-generation="b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4dd4e">\n<ul><li><strong><a id="listpages-spinner-row-one" href="/listpages-spinner-row-one">Spinner Row One</a></strong></li></ul>\n<div class="pager" data-lp-key="p"><span class="pager-no">page 1 of 2</span><span class="current">1</span><span class="target"><a id="listpages-spinner-page-two" href="/listpages-spinner/p/2">2</a></span><span class="target"><a href="/listpages-spinner/p/2">next »</a></span></div>\n</div>'
  },
  "listpages-spinner-native": {
    page_id: 3000511,
    revision_id: 9000511,
    page_created_at: "2026-11-09T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-11-09T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    from_wikidot: false,
    title: "ListPages Spinner Native",
    slug: "listpages-spinner-native",
    tags: ["fixture"],
    rating: 0,
    wikitext: '[[module ListPages category="*" perPage="1"]]%%title%%[[/module]]',
    compiled_body_html:
      '<div class="list-pages-box" data-lp-id="lp-9f2c1a4b3d5e6f708192a3b4" data-lp-key="p" data-lp-page="3000511" data-lp-route="listpages-spinner-native" data-lp-generation="b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4dd4e">\n<ul><li><strong><a id="listpages-spinner-native-row-one" href="/listpages-spinner-native-row-one">Spinner Row One</a></strong></li></ul>\n<div class="pager" data-lp-key="p"><span class="pager-no">page 1 of 2</span><span class="current">1</span><span class="target"><a id="listpages-spinner-native-page-two" href="/listpages-spinner-native/p/2">2</a></span><span class="target"><a href="/listpages-spinner-native/p/2">next »</a></span></div>\n</div>'
  },
  "listpages-navigation": {
    page_id: 3000400,
    revision_id: 9000400,
    page_created_at: "2026-07-28T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-28T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "ListPages Navigation",
    slug: "listpages-navigation",
    tags: ["fixture"],
    rating: 0,
    wikitext: '[[module ListPages perPage="1"]]%%title%%[[/module]]',
    compiled_body_html: "<p>ListPages navigation fixture.</p>"
  },
  "newpage-helper": {
    page_id: 3000410,
    revision_id: 9000410,
    page_created_at: "2026-07-29T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-29T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "NewPage Helper",
    slug: "newpage-helper",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      '[[module NewPage button="Default create"]]\n[[module NewPage mode="save-and-go" tags="alpha beta" parent="main" button="Autosave"]]\n[[module NewPage template="template:fixture-newpage-template-a" tags="alpha beta" parent="main" button="Template"]]',
    compiled_body_html:
      '<div id="default-newpage" class="new-page-box" style="text-align: center; margin: 1em 0;"><form action="dummy.html" method="get" onsubmit="WIKIDOT.modules.NewPageHelperModule.listeners.create(event);"><input class="text" name="pageName" type="text" size="30" maxlength="128" style="margin: 1px" aria-label="Name of the new page"/><input type="submit" class="button" value="Default create" style="margin: 1px;"/></form></div><div id="autosave-newpage" class="new-page-box" style="text-align: center; margin: 1em 0;"><form action="dummy.html" method="get" onsubmit="WIKIDOT.modules.NewPageHelperModule.listeners.create(event);"><input class="text" name="pageName" type="text" size="30" maxlength="128" style="margin: 1px" aria-label="Name of the new page"/><input type="submit" class="button" value="Autosave" style="margin: 1px;"/><input type="hidden" name="mode" value="save-and-go"/><input type="hidden" name="tags" value="alpha beta"/><input type="hidden" name="parent" value="main"/></form></div><div id="template-newpage" class="new-page-box" style="text-align: center; margin: 1em 0;"><form action="dummy.html" method="get" onsubmit="WIKIDOT.modules.NewPageHelperModule.listeners.create(event);"><input class="text" name="pageName" type="text" size="30" maxlength="128" style="margin: 1px" aria-label="Name of the new page"/><input type="submit" class="button" value="Template" style="margin: 1px;"/><input type="hidden" name="template" value="1469068384"/><input type="hidden" name="tags" value="alpha beta"/><input type="hidden" name="parent" value="main"/></form></div>'
  },
  "gallery-lightbox": {
    page_id: 3000415,
    revision_id: 9000415,
    page_created_at: "2026-08-19T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-19T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Gallery Lightbox",
    slug: "gallery-lightbox",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      '[[gallery]]\n: first.png\n: second.png\n[[/gallery]]\n\n[[gallery viewer="false"]]\n: disabled.png\n[[/gallery]]\n\n[[gallery]]\n: broken.png\n[[/gallery]]',
    compiled_body_html:
      '<div class="gallery-box" id="gallery-box-1" data-gallery-viewer="true"><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-viewer-one" href="/gallery-image-one.webp" class="with-lb" title="First image"><img src="/gallery-thumb-one.webp" alt="first" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-viewer-two" href="/gallery-image-two.webp" class="with-lb" title="Second image"><img src="/gallery-thumb-two.webp" alt="second" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-custom-link" href="/main"><img src="/gallery-thumb-custom.webp" alt="custom" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div></div><div class="gallery-box" id="gallery-box-2" data-gallery-viewer="false"><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-viewer-disabled" href="/gallery-image-disabled.webp" class="with-lb"><img src="/gallery-thumb-disabled.webp" alt="disabled" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div></div><div class="gallery-box" id="gallery-box-3" data-gallery-viewer="true"><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-viewer-failure" href="/gallery-image-broken.webp" class="with-lb"><img src="/gallery-thumb-broken.webp" alt="broken" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div></div>'
  },
  "gallery-lightbox-resolved": {
    page_id: 3000416,
    revision_id: 9000416,
    page_created_at: "2026-08-19T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-08-19T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Gallery Lightbox Resolved",
    slug: "gallery-lightbox-resolved",
    tags: ["fixture"],
    rating: 0,
    wikitext:
      '[[code]]\n[[gallery viewer="no"]]\n[[/code]]\n\n[[include component:gallery]]\n\n[[div]][[gallery]][[/gallery]][[/div]]\n\n[[include component:gallery-off]]',
    compiled_body_html:
      '<div class="gallery-box" id="gallery-box-1" data-gallery-viewer="true"><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-resolved-included" href="/gallery-image-included.webp" class="with-lb" title="Included image"><img src="/gallery-thumb-included.webp" alt="included" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div></div><div><div class="gallery-box" id="gallery-box-2" data-gallery-viewer="true"><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-resolved-wrapped" href="/gallery-image-wrapped.webp" class="with-lb" title="Wrapped image"><img src="/gallery-thumb-wrapped.webp" alt="wrapped" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div></div></div><div class="gallery-box" id="gallery-box-3" data-gallery-viewer="false"><div class="gallery-item thumbnail"><table><tbody><tr><td><a id="gallery-resolved-disabled" href="/gallery-image-off.webp" class="with-lb"><img src="/gallery-thumb-off.webp" alt="off" class="gallery-image-size-thumbnail"/></a></td></tr></tbody></table></div></div>'
  },
  "data-form-edit-flow:example": {
    page_id: 3000420,
    revision_id: 9000420,
    page_created_at: "2026-07-29T00:00:00Z",
    page_updated_at: null,
    page_revision_count: 1,
    revision_created_at: "2026-07-29T00:00:00Z",
    revision_user_id: 123,
    creator_user_id: 123,
    title: "Example",
    slug: "data-form-edit-flow:example",
    tags: [],
    rating: 0,
    wikitext: "name: 'Probe Name'\nchoice: a",
    compiled_body_html:
      '<table class="form-table"><tbody><tr class="form-row"><td class="form-labels"><span class="form-label">Name</span></td><td class="form-values"><span>Probe Name</span></td></tr><tr class="form-row"><td class="form-labels"><span class="form-label">Choice</span></td><td class="form-values"><span>Alpha</span></td></tr></tbody></table>'
  }
}

export const toArticleViewResult = (page: FixturePage, siteId = 6000005) => ({
  site: {
    site_id: siteId,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: null,
    deleted_at: null,
    from_wikidot: false,
    slug: siteId === 6000006 ? "www" : "scp-wiki",
    name: siteId === 6000006 ? "Wikijump" : "SCP Foundation",
    tagline: siteId === 6000006 ? "Fighting Ozone Pollution" : "Secure, Contain, Protect",
    description: "Fixture site",
    locale: "en",
    default_page: "main",
    top_bar_page: null,
    side_bar_page: null,
    preferred_domain: null,
    layout: siteId === 6000006 ? "wikijump" : "wikidot",
    license: "cc-by-sa-3.0"
  },
  site_file_domain:
    siteId === 6000006 ? "www.wjfiles.localhost" : "scp-wiki.wjfiles.localhost",
  license_name: "CC BY-SA 3.0",
  license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
  user_session: null,
  article_page_cache_key: `deepwell:article-view:page:v1:site=${siteId}:page=${page.page_id}:rev=${page.revision_id}:updated=0:permission=site=0,user=0:body=fixture`,
  public_content_cache_fence: "0",
  anonymous_permission_cache_fence: "site=0,user=0",
  page: {
    type: "found",
    data: {
      options: {
        edit: false,
        title: null,
        parent: null,
        tags: null,
        no_redirect: false,
        desktop_notifications_enabled: false,
        no_render: false,
        debug: false,
        rerender: false,
        comments: false,
        history: false,
        offset: null,
        data: ""
      },
      redirect_page: page.redirect_page ?? null,
      page_lock_status: page.page_lock_status ?? null,
      wikitext: page.wikitext,
      compiled_body_html: page.compiled_body_html,
      compiled_body_styles: page.compiled_body_styles ?? [],
      compiled_top_bar_html: null,
      compiled_side_bar_html: null,
      page: {
        page_id: page.page_id,
        created_at: page.page_created_at,
        updated_at: page.page_updated_at,
        deleted_at: null,
        from_wikidot: page.from_wikidot === true,
        site_id: siteId,
        latest_revision_id: page.revision_id,
        page_category_id: 1,
        slug: page.slug,
        discussion_thread_id: null,
        theme_kind: page.theme_kind ?? "inherit",
        theme_builtin_id: page.theme_builtin_id ?? null,
        theme_external_url: page.theme_external_url ?? null,
        theme_custom_css: page.theme_custom_css ?? null,
        layout:
          siteId === 6000006 || page.slug === "vote-pane-wikijump-probe"
            ? "wikijump"
            : "wikidot"
      },
      page_revision: {
        revision_id: page.revision_id,
        revision_type: "create",
        created_at: page.revision_created_at,
        updated_at: null,
        revision_number: page.page_revision_count - 1,
        page_id: page.page_id,
        site_id: siteId,
        user_id: page.revision_user_id,
        from_wikidot: page.from_wikidot === true,
        changes: [],
        wikitext_hash: [],
        compiled_body_html_hash: [],
        compiled_top_bar_html_hash: null,
        compiled_side_bar_html_hash: null,
        compiled_at: page.revision_created_at,
        compiled_generator: "fixture",
        comments: "",
        hidden: [],
        title: page.title,
        alt_title: null,
        slug: page.slug,
        tags: page.tags
      },
      wikidot_snapshot: page.wikidot_snapshot ?? null,
      wikidot_breadcrumbs: [],
      attributions: [],
      page_rating: {
        enabled: true,
        permission: "registered",
        visibility: "visible",
        rating_type: page.slug === "page-workflow-star-probe" ? "stars" : "plus_minus"
      },
      page_discussion: { enabled: false },
      data_form: null,
      legacy_actions: [],
      rate_actions: null,
      membership_actions: [],
      meta_tags: []
    }
  }
})

export const forumPostsByPage: Record<string, FixtureForumPost[]> = {
  "xmlrpc-integer-post-page": [
    {
      id: 7000301,
      reply_to: null,
      title: "XML-RPC integer ID proof",
      content: "XML-RPC integer post ID proof body.",
      html: "<p>XML-RPC integer post ID proof body.</p>",
      created_by: "administrator",
      created_at: "2026-06-22T00:00:00Z"
    }
  ],
  "xmlrpc-post-page": [
    {
      id: 7000300,
      reply_to: null,
      title: "XML-RPC comment proof",
      content: "XML-RPC page comment proof body.",
      html: "<p>XML-RPC page comment proof body.</p>",
      created_by: "administrator",
      created_at: "2026-06-21T00:00:00Z"
    }
  ]
}

export const parentBySlug: Record<string, string | string[]> = {
  "scp-173": "scp-173-parent",
  "public-child-private-parent": "private-page",
  "ambiguous-parent-child": ["main", "scp-173-parent"],
  "page-tree-public-child": "scp-173-parent",
  "page-tree-private-child": "scp-173-parent",
  "fragment:page-tree-child": "scp-173-parent"
}

export const privateChildSlugs = new Set(["page-tree-private-child"])

export const backlinksByPage: Record<string, { slug: string; title: string }[]> = {
  "scp-173": [{ slug: "scp-173-parent", title: "SCP Foundation" }]
}

export const watchersByPageId: Record<
  number,
  {
    "user-id": number
    "user-slug": string
    "user-name": string
    "user-karma": number
    "user-avatar-data": string
    "user-profile-url": string
  }[]
> = {
  3000340: [
    {
      "user-id": 19_000_001,
      "user-slug": "watcher-fixture",
      "user-name": "Watcher Fixture",
      "user-karma": 0,
      "user-avatar-data": "",
      "user-profile-url": "/-/user/watcher-fixture"
    },
    {
      "user-id": 19_000_002,
      "user-slug": "second-watcher",
      "user-name": "Second Watcher",
      "user-karma": 0,
      "user-avatar-data": "",
      "user-profile-url": "/-/user/second-watcher"
    }
  ]
}

export const toPageResult = (
  page: FixturePage | null,
  details: PageDetails
): Record<string, unknown> | null => {
  if (!page) return null

  const result: Record<string, unknown> = {
    page_created_at: page.page_created_at,
    page_id: page.page_id,
    page_updated_at: page.page_updated_at,
    page_revision_count: page.page_revision_count,
    revision_id: page.revision_id,
    revision_created_at: page.revision_created_at,
    revision_user_id: page.revision_user_id,
    title: page.title,
    slug: page.slug,
    tags: page.tags,
    rating: page.rating
  }

  if (details.wikitext) result.wikitext = page.wikitext
  if (details.compiled_html) {
    result.compiled_body_html = page.compiled_body_html
    result.compiled_body_styles = page.compiled_body_styles ?? []
  }
  return result
}
