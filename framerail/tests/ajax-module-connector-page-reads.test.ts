import assert from "node:assert/strict"
import { createHash } from "node:crypto"
import test from "node:test"

import {
  type WikidotWhoRatedVote,
  renderWikidotPageFiles,
  renderWikidotPageRevisionList,
  renderWikidotPageRevisionSource,
  renderWikidotPageRevisionVersion,
  renderWikidotEditMeta,
  renderWikidotWhoRated,
  renderWikidotWhoRatedUnavailable,
  renderWikidotViewSource
} from "../src/lib/server/ajax-module-connector-page-reads.ts"

const ROBOTS_META = {
  name: "robots",
  content:
    "noindex,nofollow,nosnippet,noimageindex,noarchive,notranslate,max-snippet:0,max-image-preview:none,max-video-preview:0",
  all_pages: true
}

const sha256 = (value: string) => createHash("sha256").update(value).digest("hex")

test("renders the captured EditMeta empty-page body byte for byte", () => {
  assert.equal(
    sha256(renderWikidotEditMeta([ROBOTS_META])),
    "ba74cf64542995d0f634b0ec5a4b28b2a3bc445ef0d1c6c6a12284c8f24e55d1"
  )
})

test("renders site and page EditMeta rows in the captured DOM order", () => {
  const body = renderWikidotEditMeta([
    ROBOTS_META,
    { name: "codex-probe-b", content: "Second", all_pages: false },
    { name: "codex-probe-a", content: "Alpha & <Beta>", all_pages: false }
  ])
  assert.equal(
    sha256(body),
    "6027f151ed85262ec164df909916e1c0b0c038ea74017c84bbe37c1068e62d24"
  )
  assert.match(body, /content="Alpha &amp; &lt;Beta&gt;"/u)
  assert.match(body, /\(all pages\)/u)
})

test("renders the captured EditMeta update and delete result byte for byte", () => {
  assert.equal(
    sha256(
      renderWikidotEditMeta([
        ROBOTS_META,
        { name: "codex-probe-a", content: "Updated", all_pages: false }
      ])
    ),
    "2f40950e801e9a09a53677078e9bbc4e52b080c5c01b4feec540188b5308cb86"
  )
})

test("renders page source in the Wikidot client parsing boundary", () => {
  assert.equal(
    renderWikidotViewSource('alpha < beta & [[div title="x"]]'),
    '<h1>Page Source</h1>\n\n<div class="page-source">\n\talpha &lt; beta &amp; [[div title=&quot;x&quot;]]\n</div>\n'
  )
})

test("renders a deleted WhoRated voter with the live placeholder markup", () => {
  assert.equal(
    renderWikidotWhoRated([
      {
        user_id: 11111,
        user: {
          "user-id": 11111,
          "user-name": "Voter One",
          "user-slug": "voter-one"
        },
        value: 1
      },
      { user_id: 9801497, user: null, value: 1 },
      { user_id: 9023808, user: null, value: -1 }
    ]),
    '<h2>Users who rated:</h2>\n\n<div style="-moz-column-count:3"><span class="printuser avatarhover"><a href="https://www.wikidot.com/user:info/voter-one" onclick="WIKIDOT.page.listeners.userInfo(11111); return false;">Voter One</a></span>\n        <span style="color:#777">\n                    +              </span><br/><span class="printuser deleted" data-id="9801497"><img class="small" src="https://www.wikidot.com/common--images/avatars/default/a16.png" alt=""/>(account deleted)</span>\n        <span style="color:#777">\n                    +              </span><br/><span class="printuser deleted" data-id="9023808"><img class="small" src="https://www.wikidot.com/common--images/avatars/default/a16.png" alt=""/>(account deleted)</span>\n        <span style="color:#777">\n                    -              </span><br/></div>'
  )
})

test("renders typed WhoRated votes in the exact wikidot.py DOM boundary", () => {
  assert.equal(
    renderWikidotWhoRated([
      {
        user: {
          "user-id": 11111,
          "user-name": "Voter <One>",
          "user-slug": "voter-one"
        },
        value: 1
      },
      {
        user: {
          "user-id": 22222,
          "user-name": "Voter Two",
          "user-slug": "voter-two"
        },
        value: -1
      }
    ] as WikidotWhoRatedVote[]),
    '<h2>Users who rated:</h2>\n\n<div style="-moz-column-count:3"><span class="printuser avatarhover"><a href="https://www.wikidot.com/user:info/voter-one" onclick="WIKIDOT.page.listeners.userInfo(11111); return false;">Voter &lt;One&gt;</a></span>\n        <span style="color:#777">\n                    +              </span><br/><span class="printuser avatarhover"><a href="https://www.wikidot.com/user:info/voter-two" onclick="WIKIDOT.page.listeners.userInfo(22222); return false;">Voter Two</a></span>\n        <span style="color:#777">\n                    -              </span><br/></div>'
  )
})

test("renders the observed 66-byte empty WhoRated body without identities", () => {
  const body = renderWikidotWhoRated([])
  assert.equal(
    body,
    '<h2>Users who rated:</h2>\n\n<div style="-moz-column-count:3"></div>'
  )
  assert.equal(body.length, 66)
})

test("WhoRated rejects unevidenced vote values instead of widening its DOM", () => {
  assert.throws(
    () =>
      renderWikidotWhoRated([
        {
          user: {
            "user-id": 11111,
            "user-name": "Voter One",
            "user-slug": "voter-one"
          },
          value: 5
        }
      ] as WikidotWhoRatedVote[]),
    /only observed plus\/minus/u
  )
})

test("WhoRated unavailable state keeps the dialog title with no roster markup", () => {
  const body = renderWikidotWhoRatedUnavailable()
  assert.match(body, /^<h2>Users who rated:<\/h2>/u)
  assert.match(body, /not imported/u)
  assert.doesNotMatch(body, /-moz-column-count/u)
  assert.doesNotMatch(body, /printuser/u)
  assert.doesNotMatch(body, /user:info\//u)
})

test("renders attached files in the Wikidot client parsing boundary", () => {
  const body = renderWikidotPageFiles(
    "drafts:client parity",
    [
      {
        file_id: 402,
        name: 'alpha & "beta".txt',
        mime: "text/plain",
        size: 2048
      }
    ],
    { pageId: 1956234 }
  )
  assert.match(
    body,
    /<a href="\/local--files\/drafts%3Aclient%20parity\/alpha%20%26%20%22beta%22\.txt">alpha &amp; &quot;beta&quot;\.txt<\/a>/u
  )
  assert.match(body, /<span title="text\/plain">text\/plain<\/span>/u)
  assert.match(body, /2\.00 kB/u)
  assert.match(body, /Total files: 1/u)
  assert.match(body, /id="file-row-402"/u)
  assert.match(
    body,
    /WIKIDOT\.modules\.PageFilesModule\.listeners\.fileMoreInfo\(event, 402\)/u
  )
  assert.doesNotMatch(body, /2048 Bytes/u)
  assert.doesNotMatch(body, /manage-attachments/u)
})

test("renders an empty file list without fabricating rows", () => {
  assert.equal(
    renderWikidotPageFiles("main", [], { pageId: 1956234 }),
    '<h1>Files</h1>\n\n\t<p>\n\t\tNo files attached to this page\t\t\n\t</p>\n\n<div style="margin-top:1em; text-align: center; font-size: 120%;">\n<a href="javascript:;" id="show-upload-button" class="btn btn-large btn-lg btn-primary">Upload a file from your computer</a> \n</div>\n<div id="file-action-area">\n</div>\n\n<div style="display: none" id="file-options-template">\n  <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.renameFile(event)" class="btn btn-default btn-sm btn-small">Rename</a>\n  <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.moveFile(event)" class="btn btn-default btn-sm btn-small">Move</a>\n  <a href="javascript:;" onclick="WIKIDOT.modules.PageFilesModule.listeners.deleteFile(event)" class="btn btn-danger btn-sm btn-small">Delete</a>\n</div>\n<div id="files-page-id" style="display: none">1956234</div>'
  )
})

test("renders the SCP-002 file list from the stored content-type descriptor", () => {
  const body = renderWikidotPageFiles(
    "scp-002",
    [
      {
        file_id: 23,
        name: "800px-SCP002-new.jpg",
        mime: "image/jpeg; charset=binary",
        size: 182048,
        content_type_label: "JPEG image data",
        content_type_description: "JPEG image data, EXIF standard"
      }
    ],
    { pageId: 3000000021 }
  )
  assert.match(body, /<h1>Files<\/h1>/u)
  assert.match(body, /Total files: 1/u)
  assert.match(body, /Total size: 177\.78 kB/u)
  assert.match(body, /<table class="table table-striped table-hover page-files">/u)
  assert.match(body, /<th>File name<\/th>/u)
  assert.match(body, /<th>File type<\/th>/u)
  assert.match(body, /<th>Size<\/th>/u)
  assert.match(body, /id="file-row-23"/u)
  assert.match(
    body,
    /<a href="\/local--files\/scp-002\/800px-SCP002-new\.jpg">800px-SCP002-new\.jpg<\/a>/u
  )
  assert.match(
    body,
    /<span title="JPEG image data, EXIF standard">JPEG image data<\/span>/u
  )
  assert.match(body, />\s*177\.78 kB\s*</u)
  assert.match(
    body,
    /onclick="WIKIDOT\.modules\.PageFilesModule\.listeners\.fileMoreInfo\(event, 23\)"/u
  )
  assert.match(body, /onclick="toggleFileOptions\(23\)"/u)
  assert.match(body, /<i class='icon-info'><\/i> Info<\/a>/u)
  assert.match(body, /id="files-page-id" style="display: none">3000000021</u)
  assert.doesNotMatch(body, /image\/jpeg/u)
  assert.doesNotMatch(body, /182048 Bytes/u)
  assert.doesNotMatch(body, /manage-attachments/u)
})

test("escapes stored content-type text and keeps inventory totals across a page slice", () => {
  const body = renderWikidotPageFiles(
    "scp-002",
    [
      {
        file_id: 24,
        name: "second.jpg",
        mime: "image/jpeg; charset=binary",
        size: 10,
        content_type_label: "JPEG image data",
        content_type_description: 'JPEG image data, comment: "A & B"'
      }
    ],
    { pageId: 3000000021, totalCount: 2, totalBytes: 182058 }
  )
  assert.match(body, /Total files: 2/u)
  assert.match(body, /Total size: 177\.79 kB/u)
  assert.match(body, /10 Bytes/u)
  assert.match(
    body,
    /<span title="JPEG image data, comment: &quot;A &amp; B&quot;">JPEG image data<\/span>/u
  )
  assert.match(body, /id="file-row-24"/u)
  assert.doesNotMatch(body, /id="file-row-23"/u)
  assert.doesNotMatch(body, /image\/jpeg/u)
})

test("renders typed Deepwell revisions in the wikidot.py history parser boundary", () => {
  const body = renderWikidotPageRevisionList([
    {
      revision_id: 1000003,
      revision_type: "move",
      revision_number: 2,
      created_at: "2023-11-14T22:46:40Z",
      user_id: 12345,
      author: {
        "user-id": 12345,
        "user-slug": "test-user",
        "user-name": "Test <User>",
        "user-karma": 5,
        "user-avatar-data":
          "http://www.wikidot.com/avatar.php?userid=12345&amp;size=small",
        "user-profile-url": "http://www.wikidot.com/user:info/test-user"
      },
      changes: ["slug"],
      comments: "Renamed & retained",
      wikitext: null,
      compiled_body_html: null
    },
    {
      revision_id: 1000002,
      revision_type: "regular",
      revision_number: 1,
      created_at: "2023-11-14T22:30:00Z",
      user_id: 45678,
      author: null,
      changes: ["title"],
      comments: null,
      wikitext: null,
      compiled_body_html: null
    }
  ])

  assert.match(body, /^<table class="page-history">/u)
  assert.match(body, /<tr id="revision-row-1000003"><td>2\.<\/td>/u)
  assert.match(body, /name="to" value="1000003" checked="checked"/u)
  assert.match(body, /name="from" value="1000002" checked="checked"/u)
  assert.match(body, /<td style="width: 5em" class="optionstd">/u)
  assert.match(body, /title="View page revision"[^>]*>V<\/a>/u)
  assert.match(body, /title="Revert to revision"[^>]*>R<\/a>/u)
  assert.match(
    body,
    /<span class="printuser avatarhover"><a href="https:\/\/www\.wikidot\.com\/user:info\/test-user"><img class="small" src="https:\/\/www\.wikidot\.com\/avatar\.php\?userid=12345&amp;amp;size=small" alt="Test &lt;User&gt;" style="background-image:url\(https:\/\/www\.wikidot\.com\/userkarma\.php\?u=12345\)"\/><\/a><a href="https:\/\/www\.wikidot\.com\/user:info\/test-user">Test &lt;User&gt;<\/a><\/span>/u
  )
  assert.match(
    body,
    /<td style="width: 5em"><input id="1000003" type="radio" name="from" value="1000003"/u
  )
  assert.match(
    body,
    /<span class="odate time_1700002000 format_%25e%20%25b%20%25Y%7Cagohover">14 Nov 2023 22:46<\/span>/u
  )
  assert.match(body, /Renamed &amp; retained/u)
  assert.match(body, /<span class="printuser deleted" data-id="45678"><\/span>/u)
  assert.match(
    body,
    /<td>rev\.<\/td><td>&nbsp;<\/td><td>flags<\/td><td>actions<\/td><td>by<\/td><td>date<\/td><td>comments<\/td>/u
  )
})

test("renders the zero-based live revision sequence and English create title", () => {
  const revision = (revisionNumber: number, revisionType: "regular" | "create") => ({
    revision_id: 2000000 + revisionNumber,
    revision_type: revisionType,
    revision_number: revisionNumber,
    timeline_number: revisionNumber,
    created_at: "2022-09-14T20:06:08Z",
    user_id: 7,
    author: null,
    changes: revisionType === "create" ? [] : ["tags"],
    comments: null,
    wikitext: null,
    compiled_body_html: null
  })
  const body = renderWikidotPageRevisionList([
    revision(3, "regular"),
    revision(2, "regular"),
    revision(1, "regular"),
    revision(0, "create")
  ])

  assert.match(body, /<tr id="revision-row-2000003"><td>3\.<\/td>/u)
  assert.match(body, /<tr id="revision-row-2000002"><td>2\.<\/td>/u)
  assert.match(body, /<tr id="revision-row-2000001"><td>1\.<\/td>/u)
  assert.match(body, /<tr id="revision-row-2000000"><td>0\.<\/td>/u)
  assert.match(body, /<span class="spantip" title="new page created">N<\/span>/u)
  assert.match(body, /name="to" value="2000003" checked="checked"/u)
  assert.match(body, /name="from" value="2000002" checked="checked"/u)
  assert.match(
    body,
    /<span class="odate time_1663185968 format_%25e%20%25b%20%25Y%7Cagohover">14 Sep 2022 20:06<\/span>/u
  )
})

test("History flags and headers use the shared localized Wikidot contract", () => {
  const body = renderWikidotPageRevisionList(
    [
      {
        revision_id: 1000004,
        revision_type: "regular",
        revision_number: 3,
        created_at: "2023-11-14T22:46:40Z",
        user_id: 12345,
        author: {
          "user-id": 12345,
          "user-slug": "test-user",
          "user-name": "Test User",
          "user-karma": 0,
          "user-avatar-data":
            "http://www.wikidot.com/avatar.php?userid=12345&amp;size=small",
          "user-profile-url": "http://www.wikidot.com/user:info/test-user"
        },
        changes: ["wikitext"],
        comments: "Source",
        wikitext: null,
        compiled_body_html: null
      },
      {
        revision_id: 1000003,
        revision_type: "regular",
        revision_number: 2,
        created_at: "2023-11-14T22:30:00Z",
        user_id: 12345,
        author: {
          "user-id": 12345,
          "user-slug": "test-user",
          "user-name": "Test User",
          "user-karma": 0,
          "user-avatar-data":
            "http://www.wikidot.com/avatar.php?userid=12345&amp;size=small",
          "user-profile-url": "http://www.wikidot.com/user:info/test-user"
        },
        changes: ["tags"],
        comments: "Tags",
        wikitext: null,
        compiled_body_html: null
      }
    ],
    "ja-JP"
  )

  assert.equal((body.match(/<td\b[^>]*>/gu) ?? []).length, 21)
  assert.match(
    body,
    /<td>フラグ<\/td><td>アクション<\/td><td>by<\/td><td>日付<\/td><td>コメント<\/td>/u
  )
  assert.match(body, /title="コンテンツソースが変更されました">S<\/span>/u)
  assert.match(body, /title="タグが変更されました">A<\/span>/u)
  assert.equal((body.match(/class="optionstd"/gu) ?? []).length, 2)
  assert.equal((body.match(/>R<\/a>/gu) ?? []).length, 1)
  assert.doesNotMatch(body, /Metadata changed|class="spantip" title=""/u)
})

test("renders historical source and compiled HTML without exposing source markup", () => {
  const revision = {
    revision_id: 1000003,
    revision_type: "regular",
    revision_number: 2,
    created_at: "2023-11-14T22:46:40Z",
    user_id: 12345,
    author: null,
    changes: ["wikitext"],
    comments: null,
    wikitext: 'alpha < beta & [[div title="x"]]',
    compiled_body_html: '<p class="historical">Rendered revision</p>'
  }

  const escapedSource =
    '<div class="page-source">alpha &lt; beta &amp; [[div title=&quot;x&quot;]]</div>'
  const compiledBody = '<p class="historical">Rendered revision</p>'
  assert.equal(
    renderWikidotPageRevisionSource(revision),
    `<h2>Page source for revision no. 2</h2>\n${escapedSource}`
  )
  const version = renderWikidotPageRevisionVersion(revision)
  assert.equal(version.endsWith(`\n\n\n\n${compiledBody}`), true)
  assert.match(version, /<div id="page-version-info">/u)
  assert.doesNotMatch(version, /\[\[div|page-source/u)
})

test("revision source heading uses the history list number and keeps the escaped source", () => {
  const wikitext = 'alpha < beta & [[div title="x"]]'
  const escapedSource =
    '<div class="page-source">alpha &lt; beta &amp; [[div title=&quot;x&quot;]]</div>'
  const revision = (revisionNumber: number, timelineNumber?: number) => ({
    revision_id: 2000000 + revisionNumber,
    revision_type: "regular" as const,
    revision_number: revisionNumber,
    ...(timelineNumber === undefined ? {} : { timeline_number: timelineNumber }),
    created_at: "2022-09-14T20:06:08Z",
    user_id: 7,
    author: null,
    changes: ["wikitext"],
    comments: null,
    wikitext,
    compiled_body_html: null
  })

  assert.equal(
    renderWikidotPageRevisionSource(revision(0)),
    `<h2>Page source for revision no. 0</h2>\n${escapedSource}`
  )
  assert.equal(
    renderWikidotPageRevisionSource(revision(4, 3)),
    `<h2>Page source for revision no. 3</h2>\n${escapedSource}`
  )
  assert.equal(
    renderWikidotPageRevisionSource(revision(9, 0)),
    `<h2>Page source for revision no. 0</h2>\n${escapedSource}`
  )
  assert.equal(
    renderWikidotPageRevisionSource({ ...revision(2), wikitext: null }),
    '<h2>Page source for revision no. 2</h2>\n<div class="page-source"></div>'
  )
})

test("wraps the historical compiled body in the page-version-info table", () => {
  const compiledBody = '<div class="error-block">stored &amp; literal</div>'
  const revision = {
    revision_id: 1495420157,
    revision_type: "regular" as const,
    revision_number: 4,
    timeline_number: 3,
    created_at: "2023-11-14T22:46:40Z",
    user_id: 1414765,
    author: {
      "user-id": 1414765,
      "user-slug": "doctor-cimmerian",
      "user-name": "Doctor <Cimmerian>",
      "user-karma": 1,
      "user-avatar-data": "http://www.wikidot.com/avatar.php?userid=1414765&size=small",
      "user-profile-url": "http://www.wikidot.com/user:info/doctor-cimmerian"
    },
    changes: ["wikitext"],
    comments: "Renamed & <kept>",
    slug: "about & <scp>",
    wikitext: '[[module Redirect destination="about"]]',
    compiled_body_html: compiledBody
  }
  const printuser =
    '<span class="printuser avatarhover"><a href="https://www.wikidot.com/user:info/doctor-cimmerian" onclick="WIKIDOT.page.listeners.userInfo(1414765); return false;"  ><img class="small" src="https://www.wikidot.com/avatar.php?userid=1414765&amp;size=small" alt="Doctor &lt;Cimmerian&gt;" style="background-image:url(https://www.wikidot.com/userkarma.php?u=1414765)"/></a><a href="https://www.wikidot.com/user:info/doctor-cimmerian" onclick="WIKIDOT.page.listeners.userInfo(1414765); return false;" >Doctor &lt;Cimmerian&gt;</a></span>'

  assert.equal(
    renderWikidotPageRevisionVersion(revision),
    `<div id="page-version-info">
\t\t<table>
\t\t\t<tr>
\t\t\t\t<td>
\t\t\t\t\tRevision no.:
\t\t\t\t</td>
\t\t\t\t<td>\t
\t\t\t\t\t3
\t\t\t\t</td>
\t\t\t</tr>
\t\t\t<tr>
\t\t\t\t<td>Date created:</td>
\t\t\t\t<td>
\t\t\t\t\t<span class="odate time_1700002000 format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%7Cagohover">14 Nov 2023 22:46</span>
\t\t\t\t</td>
\t\t\t</tr>
\t\t\t<tr>
\t\t\t\t<td>By:</td>
\t\t\t\t<td>
\t\t\t\t\t${printuser}
\t\t\t\t</td>
\t\t\t</tr>
\t\t\t<tr>
\t\t\t\t<td>
\t\t\t\t\tPage name:
\t\t\t\t</td>
\t\t\t\t<td>\t
\t\t\t\t\tabout &amp; &lt;scp&gt;
\t\t\t\t</td>
\t\t\t</tr>
\t\t</table>
\t\t<div style="margin: 4px 0">
\t\t\t<em>Renamed &amp; &lt;kept&gt;</em>
\t\t</div>
\t\t\t\t<a href="javascript:void(0)" onclick="OZONE.visuals.scrollTo('action-area')">Down to versions</a>
\t\t| <a href="javascript:void(0)" onclick="document.getElementById('page-version-info').style.display='none'">Close this box</a>
\t</div>\n\n\n\n${compiledBody}`
  )

  const bare = renderWikidotPageRevisionVersion({
    ...revision,
    revision_number: 9,
    timeline_number: 0,
    author: null,
    user_id: 45678,
    comments: "",
    slug: null,
    compiled_body_html: null
  })
  assert.match(bare, /\n\t\t\t\t\t0\n/u)
  assert.doesNotMatch(bare, />\s*9\s*</u)
  assert.match(bare, /<span class="printuser deleted" data-id="45678"><\/span>/u)
  assert.doesNotMatch(bare, /margin: 4px 0/u)
  assert.match(
    bare,
    /\n\t\t\t\t\t\n\t\t\t\t<\/td>\n\t\t\t<\/tr>\n\t\t<\/table>\n\t\t\t\t<a /u
  )
  assert.equal(bare.endsWith("\t</div>\n\n\n\n"), true)
  assert.doesNotMatch(bare, /error-block/u)
})
