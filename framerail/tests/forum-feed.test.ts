import assert from "node:assert/strict"
import test from "node:test"

import { hasInvalidXmlC0 } from "../src/lib/server/feed-xml.ts"
import {
  buildWikidotForumFeedXml,
  formatWikidotForumFeedDate,
  parseWikidotForumFeed,
  wikidotForumFeedHeaders
} from "../src/lib/server/forum-feed.ts"

const output = {
  scope: "site" as const,
  site_name: 'SCP & "Test"',
  site_description: "Secure <safe> & sound",
  items: [
    {
      forum_post_id: 91,
      forum_thread_id: 42,
      created_at: "2026-10-07T12:21:30Z",
      title: "Post & <title>",
      thread_title: "Thread's title",
      thread_slug: "thread-title",
      page_slug: null,
      forum_group_id: 2,
      forum_group_name: "Group",
      forum_category_id: 8,
      forum_category_name: "Category",
      forum_category_slug: "category",
      author_user_id: 17,
      author_name: "Author & User",
      content_html: "<p>One ]]> two</p>"
    }
  ]
}

test("forum RSS uses local identifiers, public channel metadata, and safe CDATA", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/posts.xml",
    "posts",
    output,
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(
    xml,
    /^<\?xml version="1\.0" encoding="UTF-8" \?>\n<rss version="2\.0" xmlns:content=/
  )
  assert.match(xml, /<title>SCP &amp; &quot;Test&quot; - new forum posts<\/title>/)
  assert.match(xml, /<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/start<\/link>/)
  assert.match(
    xml,
    /<description>Posts in forums of the site &quot;SCP &amp; &quot;Test&quot;&quot; - Secure &lt;safe&gt; &amp; sound<\/description>/
  )
  assert.match(
    xml,
    /<guid>http:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-42#post-91<\/guid>/
  )
  assert.match(
    xml,
    /<title>Post &amp; &lt;title&gt;<\/title>\n\t\t\t<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-42\/thread-title#post-91<\/link>\n\t\t\t<description\/>/
  )
  assert.match(
    xml,
    /<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-42\/thread-title#post-91<\/link>/
  )
  assert.match(xml, /<wikidot:authorUserId>17<\/wikidot:authorUserId>/)
  assert.match(xml, /<pubDate>Wed, 07 Oct 2026 12:21:30 \+0000<\/pubDate>/)
  assert.match(xml, /<!\[CDATA\[\n\t\t\t\t<p>One \]\]\]\]><!\[CDATA\[> two<\/p>/)
  assert.match(
    xml,
    /Forum category: <a href="https:\/\/scp-wiki\.wikijump\.localhost\/forum\/c-8">Group \/ Category<\/a>/
  )
  assert.match(
    xml,
    /Forum thread: <a href="https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-42\/thread-title">Thread&#039;s title<\/a>/
  )
})

test("thread RSS uses the thread identity and UTC dates", () => {
  const xml = buildWikidotForumFeedXml(
    "https://example.wikijump.localhost/feed/forum/threads.xml",
    "threads",
    output,
    new Date("2026-10-07T16:53:15Z")
  )

  assert.match(xml, /<title>Thread&#039;s title<\/title>/)
  assert.match(xml, /<guid>http:\/\/example\.wikijump\.localhost\/forum\/t-42<\/guid>/)
  assert.match(
    xml,
    /<link>https:\/\/example\.wikijump\.localhost\/forum\/t-42\/thread-title<\/link>/
  )
  assert.equal(
    formatWikidotForumFeedDate(new Date("2026-10-07T16:53:15Z")),
    "Wed, 07 Oct 2026 16:53:15 +0000"
  )
})

test("forum RSS responses use the observed XML content type and cache policy", () => {
  const headers = wikidotForumFeedHeaders()
  assert.equal(headers.get("content-type"), "text/xml;charset=utf-8")
  assert.equal(headers.get("cache-control"), "no-cache, must-revalidate")
  assert.equal(headers.get("expires"), "Mon, 26 Jul 1997 05:00:00 GMT")
})

const scopedCategoryOutput = {
  ...output,
  scope: "category" as const,
  forum_group_name: "Group",
  forum_category_id: 50864,
  forum_category_name: "Per page discussions"
}

const scopedThreadOutput = {
  ...output,
  scope: "thread" as const,
  forum_thread_id: 17768232,
  forum_thread_title: "National Fog Safety Initiative"
}

test("scoped category and thread RSS links resolve legacy Wikidot feed names", () => {
  assert.deepEqual(parseWikidotForumFeed("threads.xml"), { kind: "threads" })
  assert.deepEqual(parseWikidotForumFeed("posts.xml"), { kind: "posts" })
  assert.deepEqual(parseWikidotForumFeed("ct-50864.xml"), {
    kind: "threads",
    categoryId: 50864
  })
  assert.deepEqual(parseWikidotForumFeed("cp-50864.xml"), {
    kind: "posts",
    categoryId: 50864
  })
  assert.deepEqual(parseWikidotForumFeed("t-17768232.xml"), {
    kind: "posts",
    threadId: 17768232
  })
  // The route family owns every /feed/forum/* name: unsupported spellings fail
  // closed instead of falling through to the wiki-page view.
  assert.equal(parseWikidotForumFeed("ct-.xml"), null)
  assert.equal(parseWikidotForumFeed("ct-abc.xml"), null)
  assert.equal(parseWikidotForumFeed("ct-1"), null)
  assert.equal(parseWikidotForumFeed("t-0.xml"), null)
  assert.equal(parseWikidotForumFeed("t--5.xml"), null)
  assert.equal(parseWikidotForumFeed("other.xml"), null)
  assert.equal(parseWikidotForumFeed(""), null)
})

test("scoped category RSS names the category and stays on the local origin", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/ct-50864.xml",
    "threads",
    scopedCategoryOutput,
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(
    xml,
    /<title>SCP &amp; &quot;Test&quot; - new forum threads in category &quot;Group \/ Per page discussions&quot;<\/title>/
  )
  assert.match(
    xml,
    /<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/c-50864<\/link>/
  )
  assert.match(
    xml,
    /<description>Threads in forum category &quot;Group \/ Per page discussions&quot; of the site/
  )
  assert.match(xml, /<guid>http:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-42<\/guid>/)
})

test("scoped category post RSS uses the posts channel spelling", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/cp-50864.xml",
    "posts",
    scopedCategoryOutput,
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(
    xml,
    /<title>SCP &amp; &quot;Test&quot; - new forum posts in category &quot;Group \/ Per page discussions&quot;<\/title>/
  )
  assert.match(
    xml,
    /<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/c-50864<\/link>/
  )
  assert.match(
    xml,
    /<title>Post &amp; &lt;title&gt;<\/title>\n\t\t\t<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-42\/thread-title#post-91<\/link>/
  )
})

test("thread RSS uses the observed page discussion channel title", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/t-17768232.xml",
    "posts",
    scopedThreadOutput,
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(
    xml,
    /<title>Comments for page &quot;National Fog Safety Initiative&quot;<\/title>/
  )
  assert.match(
    xml,
    /<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-17768232<\/link>/
  )
  assert.match(
    xml,
    /<description>Posts in forum thread &quot;National Fog Safety Initiative&quot; of the site/
  )
  assert.match(xml, /#post-91<\/link>/)
  assert.match(xml, /<title>Post &amp; &lt;title&gt;<\/title>/)
})

test("post RSS uses the forum permalink and the thread-feed empty title", () => {
  const pageDiscussion = {
    ...output.items[0],
    forum_post_id: 9275943,
    forum_thread_id: 17768232,
    title: "",
    thread_slug: "national-fog-safety-initiative",
    page_slug: "scp-9506"
  }
  const threadFeed = {
    ...output,
    scope: "thread" as const,
    forum_thread_id: 17768232,
    forum_thread_title: "National Fog Safety Initiative",
    items: [pageDiscussion]
  }
  const untitled = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/t-17768232.xml",
    "posts",
    threadFeed,
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(
    untitled,
    /<title>\(no title\)<\/title>\n\t\t\t<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-17768232\/national-fog-safety-initiative#post-9275943<\/link>/
  )
  assert.equal(untitled.includes("/scp-9506/comments/show"), false)

  const titled = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/t-17768232.xml",
    "posts",
    {
      ...threadFeed,
      items: [{ ...pageDiscussion, title: "Kept title" }]
    },
    new Date("2026-10-07T16:54:02Z")
  )
  assert.match(
    titled,
    /<title>Kept title<\/title>\n\t\t\t<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-17768232\/national-fog-safety-initiative#post-9275943<\/link>/
  )
  assert.equal(titled.includes("(no title)"), false)

  const siteUntitled = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/posts.xml",
    "posts",
    { ...output, items: [pageDiscussion] },
    new Date("2026-10-07T16:54:02Z")
  )
  assert.match(
    siteUntitled,
    /<title\/>\n\t\t\t<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-17768232\/national-fog-safety-initiative#post-9275943<\/link>/
  )
  assert.equal(siteUntitled.includes("(no title)"), false)
  assert.equal(siteUntitled.includes("/scp-9506/comments/show"), false)

  const siteTitled = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/posts.xml",
    "posts",
    {
      ...output,
      items: [
        {
          ...output.items[0],
          forum_post_id: 9277324,
          forum_thread_id: 18551094,
          title: "It's a +1 from me",
          thread_slug: "scp-l098",
          page_slug: "scp-l098"
        }
      ]
    },
    new Date("2026-10-07T16:54:02Z")
  )
  assert.match(
    siteTitled,
    /<title>It&#039;s a \+1 from me<\/title>\n\t\t\t<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/t-18551094\/scp-l098#post-9277324<\/link>/
  )
})

test("site RSS channel stays the observed site-wide pair", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/posts.xml",
    "posts",
    output,
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(xml, /<title>SCP &amp; &quot;Test&quot; - new forum posts<\/title>/)
  assert.match(xml, /<link>https:\/\/scp-wiki\.wikijump\.localhost\/forum\/start<\/link>/)
  assert.match(
    xml,
    /<description>Posts in forums of the site &quot;SCP &amp; &quot;Test&quot;&quot; - Secure &lt;safe&gt; &amp; sound<\/description>/
  )
})

test("forum RSS shares the feed XML strip of invalid C0 controls", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/threads.xml",
    "threads",
    {
      ...output,
      site_name: "Site\u0001Name\u001f",
      items: [
        {
          ...output.items[0],
          thread_title: "Thread\u0001Title\u001f<&>",
          author_name: "Eve\u0001\u001f"
        }
      ]
    },
    new Date("2026-10-07T16:54:02Z")
  )

  assert.ok(!hasInvalidXmlC0(xml))
  assert.ok(xml.includes("<title>ThreadTitle&lt;&amp;&gt;</title>"))
  assert.ok(xml.includes("<wikidot:authorName>Eve</wikidot:authorName>"))
  assert.ok(xml.includes("<title>SiteName - new forum threads</title>"))
})

test("forum RSS strips XML-invalid C0 controls from CDATA post body content", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/posts.xml",
    "posts",
    {
      ...output,
      items: [
        {
          ...output.items[0],
          content_html: "<p>A\u0001B\u001fC\t\n\r & <em>markup</em></p>"
        }
      ]
    },
    new Date("2026-10-07T16:54:02Z")
  )

  assert.ok(!hasInvalidXmlC0(xml))
  assert.ok(
    xml.includes("\t\t\t\t<![CDATA[\n\t\t\t\t<p>ABC\t\n\r & <em>markup</em></p>\n"),
    "valid whitespace and markup in the post body stay byte-identical"
  )
  assert.equal(
    (xml.match(/<!\[CDATA\[/gu) ?? []).length,
    (xml.match(/\]\]>/gu) ?? []).length,
    "CDATA sections stay balanced"
  )
})

test("forum RSS keeps the CDATA ]]> split when post body controls are present", () => {
  const xml = buildWikidotForumFeedXml(
    "https://scp-wiki.wikijump.localhost/feed/forum/posts.xml",
    "posts",
    {
      ...output,
      items: [
        {
          ...output.items[0],
          forum_post_id: 92,
          content_html: "<p>\u0001one]]>two\u001f</p>"
        },
        {
          ...output.items[0],
          forum_post_id: 93,
          content_html: "<p>]]\u0001></p>"
        }
      ]
    },
    new Date("2026-10-07T16:54:02Z")
  )

  assert.ok(!hasInvalidXmlC0(xml))
  assert.ok(xml.includes("<p>one]]]]><![CDATA[>two</p>"))
  assert.ok(xml.includes("<p>]]]]><![CDATA[></p>"))
  assert.equal(
    (xml.match(/<!\[CDATA\[/gu) ?? []).length,
    (xml.match(/\]\]>/gu) ?? []).length,
    "CDATA sections stay balanced"
  )
})

test("forum RSS preserves http origin for links and GUIDs without protocol rewriting", () => {
  const xml = buildWikidotForumFeedXml(
    "http://scp-wiki.wikijump.localhost/feed/forum/threads.xml",
    "threads",
    { ...output, items: [] },
    new Date("2026-10-07T16:54:02Z")
  )

  assert.match(xml, /<link>http:\/\/scp-wiki\.wikijump\.localhost\/forum\/start<\/link>/u)
  assert.equal((xml.match(/<item>/gu) ?? []).length, 0)
})
