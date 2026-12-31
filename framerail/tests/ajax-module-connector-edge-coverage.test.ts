import assert from "node:assert/strict"
import test from "node:test"

import {
  handleAjaxModuleConnectorRequest,
  type AjaxModuleConnectorOptions
} from "../src/lib/server/ajax-module-connector.ts"

const makeRequest = (
  form: string | Record<string, string>,
  options: { method?: string; headers?: Record<string, string> } = {}
) =>
  new Request("http://scp-wiki.local/ajax-module-connector.php", {
    method: options.method ?? "POST",
    headers: {
      "content-type": "application/x-www-form-urlencoded",
      ...(typeof form === "object" && form.wikidot_token7 !== undefined
        ? { cookie: `wikidot_token7=${form.wikidot_token7}` }
        : {}),
      ...(options.headers ?? {})
    },
    body:
      (options.method ?? "POST") === "GET"
        ? undefined
        : typeof form === "string"
          ? form
          : new URLSearchParams(form)
  })

const call = async (
  form: string | Record<string, string>,
  options: Partial<AjaxModuleConnectorOptions> & { siteId: number } = {
    siteId: 6000006,
    renderListPages: async () => ({ body: "" })
  }
) => {
  const response = await handleAjaxModuleConnectorRequest(
    makeRequest(form),
    options as AjaxModuleConnectorOptions
  )
  return { response, body: await response.json() }
}

const quiet = async <T>(fn: () => Promise<T>) => {
  const original = console.error
  console.error = () => {}
  try {
    return await fn()
  } finally {
    console.error = original
  }
}

test("rejects non-POST and malformed URL encoded requests", async () => {
  const get = await handleAjaxModuleConnectorRequest(makeRequest("", { method: "GET" }), {
    siteId: 1,
    renderListPages: async () => ({ body: "" })
  })
  assert.equal(get.status, 405)
  assert.deepEqual(await get.json(), {
    status: "not_ok",
    message: "AJAX Module Connector requires POST"
  })
  const malformed = await handleAjaxModuleConnectorRequest(
    makeRequest("x", { headers: { "content-type": "text/plain" } }),
    { siteId: 1, renderListPages: async () => ({ body: "" }) }
  )
  assert.equal(malformed.status, 400)
  assert.equal((await malformed.json()).status, "not_ok")
})

test("covers ManageSite general and educational renderer boundaries", async () => {
  const general = "moduleName=managesite%2FManageSiteGeneralModule"
  assert.equal((await call(`${general}&extra=x`)).body.status, "not_ok")
  assert.equal((await call(general)).body.status, "not_ok")
  assert.equal(
    (
      await call(general, {
        siteId: 9,
        renderManageSiteGeneralModule: async () => null
      })
    ).body.status,
    "not_ok"
  )
  const rendered = await call(general, {
    siteId: 9,
    renderManageSiteGeneralModule: async () => ({ status: "ok", body: "general" })
  })
  assert.equal(rendered.body.body, "general")
  const renderedScripts = await call(general, {
    siteId: 9,
    renderManageSiteGeneralModule: async () => ({
      status: "ok",
      body: "general",
      js_include: ["general.js"]
    })
  })
  assert.deepEqual(renderedScripts.body.jsInclude, ["general.js"])
  assert.equal(
    (
      await quiet(() =>
        call(general, {
          siteId: 9,
          renderManageSiteGeneralModule: async () => {
            throw new Error("general")
          }
        })
      )
    ).body.status,
    "not_ok"
  )

  const educational = "moduleName=managesite%2FManageSiteUpgradeEduModule"
  assert.equal((await call(`${educational}&extra=x`)).body.status, "not_ok")
  assert.equal((await call(educational)).body.status, "not_ok")
  assert.equal(
    (
      await call(educational, {
        siteId: 9,
        renderManageSiteEducationalModule: async () => null
      })
    ).body.status,
    "not_ok"
  )
  const edu = await call(educational, {
    siteId: 9,
    renderManageSiteEducationalModule: async () => ({ status: "ok", body: "edu" })
  })
  assert.equal(edu.body.body, "edu")
  assert.equal(
    (
      await quiet(() =>
        call(educational, {
          siteId: 9,
          renderManageSiteEducationalModule: async () => {
            throw new Error("edu")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
})

test("covers abuse flag and educational upgrade success, invalid, missing, and failure paths", async () => {
  const abuse = {
    moduleName: "Empty",
    action: "AbuseFlagAction",
    event: "flagUser",
    targetUserId: "12",
    path: "/x",
    host: "example.test",
    callbackIndex: "4"
  }
  let abuseCall: unknown
  const ok = await call(abuse, {
    siteId: 4,
    setAbuseFlag: async (input) => {
      abuseCall = input
    }
  })
  assert.equal(ok.body.status, "ok")
  assert.deepEqual(abuseCall, {
    siteId: 4,
    targetUserId: 12,
    flagged: false,
    path: "/x",
    host: "example.test"
  })
  assert.equal((await call({ ...abuse, path: "/x\0bad" })).body.status, "not_ok")
  assert.equal((await call(abuse)).body.status, "not_ok")
  assert.equal(
    (
      await quiet(() =>
        call(abuse, {
          siteId: 4,
          setAbuseFlag: async () => {
            throw new Error("abuse")
          }
        })
      )
    ).body.status,
    "not_ok"
  )

  const upgrade = {
    moduleName: "Empty",
    action: "UpgradesAction",
    event: "upgradeEdu",
    organization: "School",
    purpose: "Teaching"
  }
  let upgradeCall: unknown
  assert.equal(
    (
      await call(upgrade, {
        siteId: 4,
        upgradeEducationalSite: async (input) => {
          upgradeCall = input
        }
      })
    ).body.status,
    "ok"
  )
  assert.deepEqual(upgradeCall, {
    siteId: 4,
    organization: "School",
    purpose: "Teaching"
  })
  assert.equal((await call({ ...upgrade, purpose: "   " })).body.status, "not_ok")
  assert.equal(
    (
      await quiet(() =>
        call(upgrade, {
          siteId: 4,
          upgradeEducationalSite: async () => {
            throw new Error("upgrade")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
})

test("covers delete, rename, metadata actions and EditMeta rendering", async () => {
  const del = {
    action: "WikiPageAction",
    event: "deletePage",
    page_id: "7",
    moduleName: "Empty"
  }
  assert.equal((await call(del)).body.status, "not_ok")
  let deleted = 0
  assert.equal(
    (
      await call(del, {
        siteId: 3,
        deletePage: async () => {
          deleted++
        }
      })
    ).body.status,
    "ok"
  )
  assert.equal(deleted, 1)
  assert.equal(
    (
      await quiet(() =>
        call(del, {
          siteId: 3,
          deletePage: async () => {
            throw new Error("delete")
          }
        })
      )
    ).body.status,
    "not_ok"
  )

  const rename = {
    action: "WikiPageAction",
    event: "renamePage",
    page_id: "8",
    moduleName: "Empty",
    new_name: "new-name"
  }
  assert.equal((await call(rename)).body.status, "not_ok")
  const renamed = await call(rename, {
    siteId: 3,
    renamePage: async () => ({ locks: true })
  })
  assert.equal(renamed.body.locks, true)
  assert.equal(
    (await call(rename, { siteId: 3, renamePage: async () => ({ locks: false }) })).body
      .status,
    "ok"
  )
  assert.equal(
    (
      await quiet(() =>
        call(rename, {
          siteId: 3,
          renamePage: async () => {
            throw new Error("rename")
          }
        })
      )
    ).body.status,
    "not_ok"
  )

  const save = {
    moduleName: "edit/EditMetaModule",
    action: "WikiPageAction",
    event: "saveMetaTag",
    pageId: "9",
    metaName: "robots",
    metaContent: "noindex"
  }
  assert.equal((await call(save)).body.status, "not_ok")
  let saved: unknown
  assert.equal(
    (
      await call(save, {
        siteId: 3,
        saveMetaTag: async (input) => {
          saved = input
        }
      })
    ).body.status,
    "ok"
  )
  assert.deepEqual(saved, {
    siteId: 3,
    pageId: 9,
    name: "robots",
    content: "noindex",
    allPages: false
  })
  assert.equal(
    (
      await call(
        { ...save, allPages: "true" },
        { siteId: 3, saveMetaTag: async () => {} }
      )
    ).body.status,
    "ok"
  )
  const remove =
    "moduleName=edit%2FEditMetaModule&action=WikiPageAction&event=deleteMetaTag&pageId=9&metaName=robots"
  assert.equal(
    (await call(remove, { siteId: 3, deleteMetaTag: async () => {} })).body.status,
    "ok"
  )
  assert.equal(
    (
      await quiet(() =>
        call(save, {
          siteId: 3,
          saveMetaTag: async () => {
            throw new Error("meta")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const edit = "moduleName=edit%2FEditMetaModule&pageId=9"
  assert.equal((await call(edit)).body.status, "not_ok")
  assert.equal(
    (
      await call(edit, {
        siteId: 3,
        renderEditMetaModule: async () => ({ status: "ok", body: "meta" })
      })
    ).body.body,
    "meta"
  )
  assert.equal(
    (
      await quiet(() =>
        call(edit, {
          siteId: 3,
          renderEditMetaModule: async () => {
            throw new Error("render meta")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
})

test("covers pagepath creation collision, permission, root creation, and failure", async () => {
  const base = {
    action: "DataFormAction",
    event: "newPage",
    category: "docs",
    parent: "",
    title: "My Page",
    moduleName: "Empty",
    callbackIndex: "1"
  }
  assert.equal((await call(base)).body.status, "not_ok")
  assert.equal(
    (await call({ ...base, category: "" }, { siteId: 1, createNewPage: async () => {} }))
      .body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(base, {
        siteId: 1,
        createNewPage: async () => {},
        canCreateNewPage: false
      })
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(base, {
        siteId: 1,
        createNewPage: async () => {},
        pageExists: async () => true
      })
    ).body.status,
    "not_ok"
  )
  const calls: unknown[] = []
  const ok = await call(base, {
    siteId: 1,
    createNewPage: async (input) => {
      calls.push(input)
    },
    pageExists: async (slug) => slug === "docs:_root"
  })
  assert.equal(ok.body.status, "ok")
  assert.equal(calls.length, 1)
  assert.equal(
    (
      await quiet(() =>
        call(base, {
          siteId: 1,
          createNewPage: async () => {
            throw new Error("create")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
})

test("covers NewPage helper failure and ForumAction post/discussion edges", async () => {
  const helper = {
    action: "misc/NewPageHelperAction",
    event: "createNewPage",
    moduleName: "Empty",
    pageName: "new-page",
    mode: "save-and-go"
  }
  assert.equal(
    (
      await quiet(() =>
        call(helper, {
          siteId: 1,
          createNewPage: async () => {
            throw new Error("helper")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const post = {
    action: "ForumAction",
    event: "savePost",
    moduleName: "Empty",
    threadId: "4",
    parentId: "",
    source: "body"
  }
  assert.equal((await call(post)).body.status, "not_ok")
  assert.equal(
    (await call(post, { siteId: 1, createForumPost: async () => ({ forum_post_id: 5 }) }))
      .body.postId,
    5
  )
  assert.equal(
    (
      await quiet(() =>
        call(post, {
          siteId: 1,
          createForumPost: async () => {
            throw new Error("post")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const discussion = {
    action: "ForumAction",
    event: "createPageDiscussionThread",
    moduleName: "Empty",
    page_id: "4",
    callbackIndex: "2"
  }
  assert.equal(
    (
      await call(
        { ...discussion, page_id: "x" },
        { siteId: 1, createPageDiscussion: async () => null }
      )
    ).body.status,
    "no_page"
  )
  assert.equal((await call(discussion)).body.status, "no_page")
  assert.equal(
    (await call(discussion, { siteId: 1, createPageDiscussion: async () => null })).body
      .status,
    "no_page"
  )
  assert.equal(
    (
      await quiet(() =>
        call(discussion, {
          siteId: 1,
          createPageDiscussion: async () => {
            throw new Error("discussion")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  assert.deepEqual(
    (
      await call(discussion, {
        siteId: 1,
        createPageDiscussion: async () => ({ thread_id: 3, thread_unix_title: "thread" })
      })
    ).body,
    {
      status: "ok",
      thread_id: 3,
      thread_unix_title: "thread",
      callbackIndex: "2",
      CURRENT_TIMESTAMP: (
        await call(discussion, {
          siteId: 1,
          createPageDiscussion: async () => ({
            thread_id: 3,
            thread_unix_title: "thread"
          })
        })
      ).body.CURRENT_TIMESTAMP
    }
  )
})

test("covers SiteChanges, BanSearch, Members, and category list callbacks", async () => {
  const changes =
    "moduleName=changes%2FSiteChangesListModule&page=1&perpage=1000&options=%7B%27all%27%3Atrue%7D&callbackIndex=3"
  assert.equal((await call(changes)).body.status, "not_ok")
  assert.equal(
    (
      await call(changes, {
        siteId: 1,
        renderSiteChangesModule: async () => ({ status: "ok", body: "changes" })
      })
    ).body.body,
    "changes"
  )
  assert.equal(
    (
      await quiet(() =>
        call(changes, {
          siteId: 1,
          renderSiteChangesModule: async () => {
            throw new Error("changes")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const ban = { moduleName: "moderation/BanSearchModule", user: " target " }
  assert.deepEqual(
    (
      await call(
        { ...ban, user: "bad user" },
        {
          siteId: 1,
          lookupBanSearch: async () => ({
            status: "ok",
            outcome: "never",
            public_reason: null
          })
        }
      )
    ).body,
    { status: "ok", outcome: "invalid" }
  )
  assert.equal((await call(ban)).body.status, "not_ok")
  assert.equal(
    (
      await call(ban, {
        siteId: 1,
        lookupBanSearch: async () => ({
          status: "ok",
          outcome: "clear",
          public_reason: null
        })
      })
    ).body.outcome,
    "clear"
  )
  assert.equal(
    (
      await quiet(() =>
        call(ban, {
          siteId: 1,
          lookupBanSearch: async () => {
            throw new Error("ban")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const members = { moduleName: "membership/MembersListModule", group: "", page: "0" }
  assert.equal((await call(members)).body.status, "not_ok")
  assert.equal(
    (
      await call(
        { ...members, extra: "x" },
        { siteId: 1, renderMembersList: async () => ({ status: "ok", body: "" }) }
      )
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(members, {
        siteId: 1,
        renderMembersList: async () => ({ status: "ok", body: "members" })
      })
    ).body.body,
    "members"
  )
  assert.equal(
    (
      await quiet(() =>
        call(members, {
          siteId: 1,
          renderMembersList: async () => {
            throw new Error("members")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const categories = { moduleName: "list/WikiCategoriesPageListModule", category_id: "4" }
  assert.equal((await call(categories)).body.status, "not_ok")
  assert.equal(
    (
      await call(categories, {
        siteId: 1,
        renderCategoriesPageList: async () => ({ status: "ok", body: "cats" })
      })
    ).body.body,
    "cats"
  )
  assert.equal(
    (
      await quiet(() =>
        call(categories, {
          siteId: 1,
          renderCategoriesPageList: async () => {
            throw new Error("cats")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
})

test("covers FlagUser, UserInfo, site tools, and page read edge envelopes", async () => {
  const flag = {
    moduleName: "report/FlagUserModule",
    targetUserId: "4",
    callbackIndex: "9"
  }
  assert.equal((await call(flag)).body.status, "not_ok")
  assert.equal(
    (
      await call(flag, {
        siteId: 1,
        renderFlagUserModule: async () => ({ status: "no_permission" })
      })
    ).body.status,
    "no_permission"
  )
  assert.equal(
    (
      await call(flag, {
        siteId: 1,
        renderFlagUserModule: async () => ({ status: "bad" })
      })
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(flag, {
        siteId: 1,
        renderFlagUserModule: async () => ({ status: "ok", body: "flag" })
      })
    ).body.body,
    "flag"
  )
  assert.equal(
    (
      await quiet(() =>
        call(flag, {
          siteId: 1,
          renderFlagUserModule: async () => {
            throw new Error("flag")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const userInfo = { moduleName: "profile/UserInfoModule", user_id: "" }
  assert.equal((await call(userInfo)).body.status, "ok")
  assert.equal((await call({ ...userInfo, user_id: "2" })).body.status, "not_ok")
  const tools = { moduleName: "sitetools/SiteToolsModule", callbackIndex: "1" }
  assert.equal((await call(tools)).body.status, "not_ok")
  assert.equal(
    (await call(tools, { siteId: 1, renderSiteToolsModule: async () => null })).body
      .status,
    "not_ok"
  )
  assert.equal(
    (
      await call(tools, {
        siteId: 1,
        renderSiteToolsModule: async () => ({ status: "ok", body: "tools" })
      })
    ).body.body,
    "tools"
  )
  assert.equal(
    (
      await quiet(() =>
        call(tools, {
          siteId: 1,
          renderSiteToolsModule: async () => {
            throw new Error("tools")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const drafts = {
    moduleName: "list/ListDraftsModule",
    callbackIndex: "4",
    location: "sitetools"
  }
  assert.equal(
    (
      await call(drafts, {
        siteId: 1,
        renderSiteToolsModule: async () => ({ status: "ok", body: "drafts" })
      })
    ).body.body,
    "drafts"
  )
  const read = {
    moduleName: "viewsource/ViewSourceModule",
    page_id: "1",
    callbackIndex: "5"
  }
  assert.equal((await call(read)).body.status, "not_ok")
  assert.equal(
    (
      await call(
        { ...read, page_id: "0" },
        { siteId: 1, renderPageReadModule: async () => ({ status: "ok", body: "never" }) }
      )
    ).body.status,
    "no_page"
  )
  assert.equal(
    (
      await call(read, {
        siteId: 1,
        renderPageReadModule: async () => ({ status: "ok", body: "source" })
      })
    ).body.body,
    "source"
  )
  assert.equal(
    (
      await quiet(() =>
        call(read, {
          siteId: 1,
          renderPageReadModule: async () => {
            throw new Error("read")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
})

test("covers page edit open, forum read, preview, search, and ListPages failures", async () => {
  const edit = {
    moduleName: "edit/PageEditModule",
    page_id: "4",
    wiki_page: "docs:page",
    mode: "page"
  }
  assert.equal((await call(edit)).body.status, "not_ok")
  assert.equal(
    (
      await call(edit, {
        siteId: 1,
        openPageEdit: async () => ({
          granted: true,
          timeLeft: 9,
          lockId: 1,
          lockSecret: "s",
          source: "x"
        })
      })
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        { ...edit, mode: "section", section: "2", force_lock: "yes" },
        {
          siteId: 1,
          openPageEdit: async () => ({
            granted: false,
            timeLeft: 3,
            conflicts: [{ userId: 1, mode: "page", secondsRemaining: 2 }]
          })
        }
      )
    ).body.locked,
    true
  )
  assert.equal(
    (
      await quiet(() =>
        call(edit, {
          siteId: 1,
          openPageEdit: async () => {
            throw new Error("edit")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const forum = { moduleName: "forum/ForumStartModule", callbackIndex: "1" }
  assert.equal((await call(forum)).body.status, "not_ok")
  assert.equal(
    (
      await call(forum, {
        siteId: 1,
        renderForumModule: async () => ({ status: "ok", body: "forum", thread_id: 7 })
      })
    ).body.threadId,
    7
  )
  assert.equal(
    (
      await quiet(() =>
        call(forum, {
          siteId: 1,
          renderForumModule: async () => {
            throw new Error("forum")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const preview = {
    moduleName: "edit/PagePreviewModule",
    mode: "syntax",
    source: "x",
    title: "T"
  }
  assert.equal((await call(preview)).body.status, "not_ok")
  assert.equal(
    (
      await call(preview, {
        siteId: 1,
        renderPagePreviewModule: async () => ({ body: "preview", styles: ["s.css"] })
      })
    ).body.body,
    "preview"
  )
  assert.equal(
    (
      await quiet(() =>
        call(preview, {
          siteId: 1,
          renderPagePreviewModule: async () => {
            throw new Error("preview")
          }
        })
      )
    ).body.status,
    "not_ok"
  )
  const search = {
    moduleName: "search/SearchModule",
    query: "abc",
    _private: "x",
    page: "1"
  }
  assert.equal((await call(search)).body.status, "not_ok")
  assert.equal(
    (
      await call(search, {
        siteId: 1,
        renderSearchModule: async (input) => ({
          body: `${input.query}:${input.parameters.page}`
        })
      })
    ).body.body,
    "abc:1"
  )
  assert.equal(
    (
      await call(search, {
        siteId: 1,
        renderSearchModule: async () => {
          throw new Error("search")
        }
      })
    ).body.status,
    "not_ok"
  )
  const list = { moduleName: "list/ListPagesModule", wikidot_token7: "token" }
  assert.equal(
    (await call("moduleName=list%2FListPagesModule&wikidot_token7=token")).body.status,
    "wrong_token7"
  )
  assert.equal(
    (
      await call(
        { ...list, _bad: "x" },
        { siteId: 1, renderListPages: async () => ({ body: "" }) }
      )
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(list, {
        siteId: 1,
        renderListPages: async () => {
          throw new Error("list")
        }
      })
    ).body.status,
    "not_ok"
  )
})

test("covers duplicate fields and unsupported terminal module responses", async () => {
  const duplicate = await call("moduleName=profile%2FUserInfoModule&user_id=&user_id=")
  assert.equal(duplicate.body.status, "not_ok")
  const unsupported = await call({ moduleName: "unknown/Module" })
  assert.equal(unsupported.body.status, "not_ok")
})

test("covers the remaining connector action, read, and validation branches", async () => {
  const malformedDelete = {
    action: "WikiPageAction",
    event: "deletePage",
    page_id: "4",
    moduleName: "Other"
  }
  assert.equal((await call(malformedDelete)).body.status, "not_ok")

  const savePage = {
    action: "WikiPageAction",
    event: "savePage",
    moduleName: "Empty",
    mode: "page",
    wiki_page: "docs:page",
    revision_id: "",
    source: "source",
    title: "title",
    comments: "comments"
  }
  for (const outcome of [
    { outcome: "page_changed" as const },
    { outcome: "other_locks" as const },
    { outcome: "commit" as const, revisionId: 17, lockRecreated: false },
    { outcome: "commit" as const, revisionId: 18, lockRecreated: true }
  ]) {
    const result = await call(savePage, { siteId: 1, savePage: async () => outcome })
    assert.equal(result.body.status, "ok")
  }
  assert.equal(
    (
      await quiet(() =>
        call(savePage, {
          siteId: 1,
          savePage: async () => {
            throw new Error("save")
          }
        })
      )
    ).body.status,
    "not_ok"
  )

  const draft = {
    action: "WikiPageAction",
    event: "checkDraftExists",
    moduleName: "Empty",
    wiki_page: "docs:page",
    lock_id: "4",
    title: "title",
    source: "source"
  }
  assert.equal(
    (await call(draft, { siteId: 1, pageDraftExists: async () => false })).body
      .draftExists,
    false
  )

  const badMeta = {
    moduleName: "edit/EditMetaModule",
    action: "WikiPageAction",
    event: "saveMetaTag",
    pageId: "9",
    metaName: ""
  }
  assert.equal(
    (await call(badMeta, { siteId: 1, saveMetaTag: async () => {} })).body.status,
    "not_ok"
  )
  const removeMeta = {
    moduleName: "edit/EditMetaModule",
    action: "WikiPageAction",
    event: "deleteMetaTag",
    pageId: "9",
    metaName: "robots"
  }
  assert.equal((await call(removeMeta)).body.status, "not_ok")

  const dataForm = {
    action: "DataFormAction",
    event: "newPage",
    category: "docs",
    parent: "",
    title: "Child",
    moduleName: "Empty"
  }
  const created: unknown[] = []
  await call(dataForm, {
    siteId: 1,
    createNewPage: async (input) => {
      created.push(input)
    },
    pageExists: async () => false
  })
  assert.equal(created.length, 2)

  const mail = {
    action: "wiki/MailFormAction",
    event: "sendForm",
    moduleName: "Empty",
    formdata: JSON.stringify({ note: "hello" }),
    formdef: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa_42"
  }
  assert.equal(
    (await call(mail, { siteId: 1, submitMailForm: async () => ({ status: "ok" }) })).body
      .status,
    "ok"
  )

  const guestPost = {
    action: "ForumAction",
    event: "savePost",
    moduleName: "Empty",
    threadId: "4",
    parentId: "2",
    source: "body",
    guestName: "Guest",
    guestEmail: "guest@example.com"
  }
  assert.equal(
    (
      await call(guestPost, {
        siteId: 1,
        createForumPost: async () => ({ forum_post_id: 6 })
      })
    ).body.postId,
    6
  )
  const disabled = Object.assign(new Error("disabled"), { code: 1328 })
  assert.equal(
    (
      await call(guestPost, {
        siteId: 1,
        createForumPost: async () => {
          throw disabled
        }
      })
    ).body.status,
    "forum_disabled"
  )

  const discussion = {
    action: "ForumAction",
    event: "createPageDiscussionThread",
    moduleName: "Empty",
    page_id: "9007199254740993"
  }
  assert.equal(
    (
      await call(discussion, {
        siteId: 1,
        createPageDiscussion: async () => ({ thread_id: 1, thread_unix_title: "x" })
      })
    ).body.status,
    "no_page"
  )
  assert.equal(
    (
      await call(
        { ...discussion, page_id: "4" },
        {
          siteId: 1,
          createPageDiscussion: async () => {
            throw disabled
          }
        }
      )
    ).body.status,
    "forum_disabled"
  )

  assert.equal(
    (
      await call(
        { moduleName: "changes/SiteChangesListModule" },
        {
          siteId: 1,
          renderSiteChangesModule: async () => ({ status: "ok", body: "never" })
        }
      )
    ).body.status,
    "not_ok"
  )

  const browserMembers = {
    moduleName: "membership/MembersListModule",
    group: "",
    order: "joined",
    page: "1",
    callbackIndex: "2"
  }
  assert.equal(
    (
      await call(browserMembers, {
        siteId: 1,
        renderMembersList: async () => ({ status: "ok", body: "members" })
      })
    ).body.body,
    "members"
  )
  for (const form of [
    { ...browserMembers, group: "x" },
    { ...browserMembers, order: "name" },
    { ...browserMembers, page: "01" }
  ]) {
    assert.equal(
      (
        await call(form, {
          siteId: 1,
          renderMembersList: async () => ({ status: "ok", body: "never" })
        })
      ).body.status,
      "not_ok"
    )
  }

  const tools = { moduleName: "sitetools/WantedPagesModule", callbackIndex: "2" }
  assert.equal(
    (
      await call(
        { ...tools, extra: "x" },
        { siteId: 1, renderSiteToolsModule: async () => null }
      )
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(
        { ...tools, callbackIndex: "1" },
        { siteId: 1, renderSiteToolsModule: async () => null }
      )
    ).body.status,
    "not_ok"
  )
  const drafts = {
    moduleName: "list/ListDraftsModule",
    callbackIndex: "4",
    location: "wrong"
  }
  assert.equal(
    (await call(drafts, { siteId: 1, renderSiteToolsModule: async () => null })).body
      .status,
    "not_ok"
  )

  const read = { moduleName: "pagerate/WhoRatedPageModule", pageId: "1" }
  assert.equal(
    (
      await call(read, {
        siteId: 1,
        renderPageReadModule: async () => ({ status: "ok", body: "never" })
      })
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        { ...read, extra: "x" },
        { siteId: 1, renderPageReadModule: async () => ({ status: "ok", body: "never" }) }
      )
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(
        {
          moduleName: "history/PageRevisionListModule",
          page_id: "1",
          options: "bad",
          perpage: "1"
        },
        { siteId: 1, renderPageReadModule: async () => ({ status: "ok", body: "never" }) }
      )
    ).response.status,
    200
  )

  const forum = { moduleName: "forum/ForumCommentsListModule", pageId: "4" }
  const renderForum = {
    siteId: 1,
    renderForumModule: async () => ({ status: "ok", body: "forum" })
  }
  assert.equal(
    (await call({ ...forum, module_body: "x" }, renderForum)).body.status,
    "not_ok"
  )
  assert.equal(
    (await call({ ...forum, unknown: "x" }, renderForum)).body.status,
    "not_ok"
  )
  assert.equal(
    (await call({ moduleName: "forum/ForumViewCategoryModule" }, renderForum)).body
      .status,
    "not_ok"
  )
  assert.equal(
    (await call({ ...forum, order: "sideways" }, renderForum)).body.status,
    "not_ok"
  )
  assert.equal(
    (await call({ moduleName: "forum/ForumStartModule", hidden: "no" }, renderForum)).body
      .status,
    "not_ok"
  )
  assert.equal(
    (
      await call(
        { moduleName: "forum/ForumViewCategoryModule", c: "00", p: "1" },
        renderForum
      )
    ).body.status,
    "not_ok"
  )

  const preview = {
    moduleName: "edit/PagePreviewModule",
    mode: "page",
    source: "x",
    title: "T"
  }
  assert.equal(
    (
      await call(
        { ...preview, extra: "x" },
        {
          siteId: 1,
          renderPagePreviewModule: async () => ({ body: "never", styles: [] })
        }
      )
    ).body.status,
    "not_ok"
  )
  assert.equal(
    (
      await call(
        { moduleName: "list/ListPagesModule", wikidot_token7: "token", foo: "bar" },
        { siteId: 1, renderListPages: async () => ({ body: "rows" }) }
      )
    ).body.body,
    "rows"
  )
  assert.equal(
    (
      await call("moduleName=list%2FListPagesModule&wikidot_token7=token", {
        siteId: 1,
        renderListPages: async () => ({ body: "never" })
      })
    ).body.status,
    "wrong_token7"
  )
})

test("covers alternate metadata, callback, and parameter branches", async () => {
  const oversized = await handleAjaxModuleConnectorRequest(
    makeRequest("x", { headers: { "content-length": "200000" } }),
    { siteId: 1, renderListPages: async () => ({ body: "" }) }
  )
  assert.equal(oversized.status, 413)

  const abuse = {
    moduleName: "Empty",
    action: "AbuseFlagAction",
    event: "flagUser",
    targetUserId: "2",
    path: "/x"
  }
  assert.equal(
    (await call({ ...abuse, flag: "yes" }, { siteId: 1, setAbuseFlag: async () => {} }))
      .body.status,
    "ok"
  )
  assert.equal(
    (await call(abuse, { siteId: 1, setAbuseFlag: async () => {} })).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        { ...abuse, callbackIndex: "1" },
        { siteId: 1, setAbuseFlag: async () => {} }
      )
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        {
          action: "WikiPageAction",
          event: "deletePage",
          page_id: "2",
          moduleName: "Empty"
        },
        { siteId: 1, deletePage: async () => {} }
      )
    ).body.status,
    "ok"
  )
  assert.equal(
    (await call({ action: "WikiPageAction", event: "deletePage", page_id: "2" })).body
      .status,
    "not_ok"
  )

  const post = {
    action: "ForumAction",
    event: "savePost",
    moduleName: "Empty",
    threadId: "2",
    parentId: "-1",
    source: "x"
  }
  assert.equal(
    (await call(post, { siteId: 1, createForumPost: async () => ({ forum_post_id: 1 }) }))
      .body.status,
    "not_ok"
  )

  const changes =
    "moduleName=changes%2FSiteChangesListModule&page=1&perpage=1000&options=%7B%27all%27%3Atrue%7D"
  assert.equal(
    (
      await call(changes, {
        siteId: 1,
        renderSiteChangesModule: async () => ({ status: "ok", body: "changes" })
      })
    ).body.status,
    "ok"
  )
  const browserChanges = {
    moduleName: "changes/SiteChangesListModule",
    page: "1",
    perpage: "20",
    options: "{'all':true}",
    pageId: "2",
    categoryId: "3"
  }
  assert.equal(
    (
      await call(browserChanges, {
        siteId: 1,
        renderSiteChangesModule: async () => ({ status: "ok", body: "changes" })
      })
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        { moduleName: "moderation/BanSearchModule", callbackIndex: "1" },
        {
          siteId: 1,
          lookupBanSearch: async () => ({
            status: "ok",
            outcome: "invalid",
            public_reason: null
          })
        }
      )
    ).body.outcome,
    "invalid"
  )

  const category = { moduleName: "list/WikiCategoriesPageListModule", category_id: "2" }
  assert.equal(
    (
      await call(category, {
        siteId: 1,
        renderCategoriesPageList: async () => ({ status: "ok", body: "x" })
      })
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        { ...category, callbackIndex: "1" },
        { siteId: 1, renderCategoriesPageList: async () => ({ status: "ok", body: "x" }) }
      )
    ).body.status,
    "ok"
  )
  const flag = { moduleName: "report/FlagUserModule", targetUserId: "2" }
  assert.equal(
    (
      await call(flag, {
        siteId: 1,
        renderFlagUserModule: async () => ({ status: "ok", body: "x" })
      })
    ).body.status,
    "ok"
  )

  const view = { moduleName: "viewsource/ViewSourceModule", page_id: "0" }
  assert.equal(
    (
      await call(view, {
        siteId: 1,
        renderPageReadModule: async () => ({ status: "ok", body: "never" })
      })
    ).body.status,
    "no_page"
  )
  assert.equal(
    (
      await call(
        { moduleName: "pagerate/WhoRatedPageModule", pageId: "0" },
        { siteId: 1, renderPageReadModule: async () => ({ status: "ok", body: "never" }) }
      )
    ).response.status,
    500
  )

  const forum = { moduleName: "forum/ForumStartModule" }
  assert.equal(
    (
      await call(forum, {
        siteId: 1,
        renderForumModule: async () => ({ status: "ok", body: "forum" })
      })
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(forum, {
        siteId: 1,
        renderForumModule: async () => ({ status: "ok", body: "forum", thread_id: 1 })
      })
    ).body.status,
    "ok"
  )

  const preview = {
    moduleName: "edit/PagePreviewModule",
    mode: "page",
    source: "x",
    title: "T"
  }
  assert.equal(
    (
      await call(
        { ...preview, callbackIndex: "1" },
        { siteId: 1, renderPagePreviewModule: async () => ({ body: "x", styles: [] }) }
      )
    ).body.status,
    "ok"
  )
  assert.equal(
    (
      await call(
        { moduleName: "search/SearchModule", q: "q" },
        { siteId: 1, renderSearchModule: async (input) => ({ body: input.query }) }
      )
    ).body.body,
    "q"
  )
  assert.equal(
    (
      await call(
        { moduleName: "search/SearchModule" },
        { siteId: 1, renderSearchModule: async (input) => ({ body: input.query }) }
      )
    ).body.body,
    ""
  )
  assert.equal(
    (await call({}, { siteId: 1, renderListPages: async () => ({ body: "never" }) })).body
      .status,
    "not_ok"
  )
  assert.equal(
    (
      await call(
        { moduleName: "list/ListPagesModule", wikidot_token7: "token", category: "docs" },
        { siteId: 1, renderListPages: async () => ({ body: "rows" }) }
      )
    ).body.body,
    "rows"
  )

  const nonErrorRequest = {
    method: "POST",
    headers: new Headers({ "content-type": "application/x-www-form-urlencoded" }),
    body: {
      getReader: () => ({
        read: () => Promise.reject({ reason: "non-error" }),
        releaseLock: () => {}
      })
    }
  } as unknown as Request
  const nonError = await handleAjaxModuleConnectorRequest(nonErrorRequest, {
    siteId: 1,
    renderListPages: async () => ({ body: "never" })
  })
  assert.equal(nonError.status, 400)
  assert.equal(
    (
      await call(
        "moduleName=list%2FListPagesModule&wikidot_token7=token&callbackIndex=1",
        { siteId: 1, renderListPages: async () => ({ body: "never" }) }
      )
    ).body.status,
    "wrong_token7"
  )
})
