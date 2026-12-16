import {
  pageCreatePermission,
  pageDelete,
  pageDeletePermission,
  pageDeletionDecide,
  pageEdit,
  pageEditPermission,
  pageGet,
  pageDraftRemove,
  pageLayout,
  pageMove,
  pageMovePermission,
  pageParentUpdate,
  pageRedirectStatus,
  pageTheme,
  wikidotPagePreview
} from "$lib/server/deepwell/page"
import { pageSave } from "$lib/server/deepwell/page-edit-lock"
import type { PageEditLockMode } from "$lib/server/deepwell/page-edit-lock"
import { pageView } from "$lib/server/deepwell/views"
import {
  failForActionError,
  pageMutationBaseSchema,
  readActionJson
} from "$lib/server/load/page/page-action-shared"
import {
  requirePageMutationUserId,
  resolvePageActionRequestContext
} from "$lib/server/load/page/page-action-context"
import { resolveLocalAuthoringMutationMarker } from "$lib/server/load/local-authoring-actor"
import type { PageActionRequestContext } from "$lib/server/load/page/page-action-context"

import {
  getPreloadBackendLocales,
  getPreloadRequestLocales
} from "$lib/server/load/preload"
import { DeleteOptions, Layout } from "$lib/types"
import { fail, superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"
import {
  boolean,
  literal,
  nullable,
  number,
  object,
  optional,
  picklist,
  strictObject,
  string,
  variant,
  enum as vEnum
} from "valibot"

import type { RequestEvent } from "@sveltejs/kit"

export async function pageDeletionDecisionAction(event: RequestEvent) {
  try {
    const { siteId, pageId, lastRevisionId, decision } = await readActionJson(
      event.request,
      strictObject({
        ...pageMutationBaseSchema,
        decision: picklist(["approve", "withdraw", "reject"])
      })
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const permission = await pageDeletePermission(context.requestContext)
    if (!permission.consensus) return fail(403, { message: "Permission denied." })
    const res = await pageDeletionDecide(
      pageId,
      lastRevisionId,
      decision,
      context.requestContext
    )
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageDeleteAction(event: RequestEvent) {
  const { request, params, getClientAddress } = event
  const requestData = await request.formData()
  const isNativeForm =
    request.headers.get("content-type")?.split(";", 1)[0].trim() ===
      "application/x-www-form-urlencoded" && !requestData.has("__superform_json")

  if (isNativeForm) {
    const submittedData = Object.fromEntries(requestData)
    const form = await superValidate(submittedData, valibot(pageDeleteNativeSchema), {
      strict: true
    })
    if (!form.valid) {
      return fail(400, { form })
    }

    const ipAddress = getClientAddress()

    try {
      const context = await resolvePageActionRequestContext(event, {
        session: "optional"
      })
      const userId = requirePageMutationUserId(context, context.siteId)
      const requestLocales = getPreloadRequestLocales(request)
      const backendLocales = getPreloadBackendLocales(requestLocales)
      const view = await pageView(
        context.siteId,
        backendLocales,
        { slug: params.slug, extra: params.extra },
        context.sessionToken
      )
      if (view.type !== "found") throw new Error("Page not found.")

      if (form.data.option === DeleteOptions.Move) {
        const res = await pageMove(
          {
            siteId: context.siteId,
            pageId: view.data.page.page_id,
            userId,
            userIpAddr: ipAddress,
            slug: params.slug ?? "",
            lastRevisionId: view.data.page_revision.revision_id,
            newSlug: form.data["new-slug"],
            revisionComments: form.data.comments
          },
          context.requestContext
        )
        return { form, res, option: DeleteOptions.Move }
      }

      const res = await pageDelete(
        {
          siteId: context.siteId,
          pageId: view.data.page.page_id,
          userId,
          userIpAddr: ipAddress,
          slug: params.slug ?? "",
          lastRevisionId: view.data.page_revision.revision_id,
          revisionComments: form.data.comments,
          deletionMessage: form.data.deletionMessage
        },
        context.requestContext
      )
      return { form, res, option: DeleteOptions.Delete }
    } catch (error) {
      return failForActionError(error, { form })
    }
  }

  const form = await superValidate(requestData, valibot(pageDeleteSchema))
  if (!form.valid) {
    return fail(400, { form })
  }

  const { slug } = params
  const ipAddress = getClientAddress()

  try {
    const { siteId, pageId, lastRevisionId, option, comments } = form.data
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "optional"
    })
    const userId = requirePageMutationUserId(context, siteId)
    if (option === DeleteOptions.Move) {
      const { newSlug } = form.data
      const res = await pageMove(
        {
          siteId,
          pageId,
          userId,
          userIpAddr: ipAddress,
          slug: slug ?? "",
          lastRevisionId,
          newSlug,
          revisionComments: comments
        },
        context.requestContext
      )
      return { form, res, option: DeleteOptions.Move }
    }

    const res = await pageDelete(
      {
        siteId,
        pageId,
        userId,
        userIpAddr: ipAddress,
        slug: slug ?? "",
        lastRevisionId,
        revisionComments: comments,
        deletionMessage: form.data.deletionMessage
      },
      context.requestContext
    )
    return { form, res, option: DeleteOptions.Delete }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const pageDeleteSchema = variant("option", [
  object({
    ...pageMutationBaseSchema,
    option: literal(DeleteOptions.Move),
    newSlug: string(),
    comments: string()
  }),
  object({
    ...pageMutationBaseSchema,
    option: literal(DeleteOptions.Delete),
    deletionMessage: optional(string()),
    comments: string()
  })
])

const pageDeleteNativeMoveSchema = strictObject({
  option: literal(DeleteOptions.Move),
  "new-slug": string(),
  comments: string()
})

const pageDeleteNativeDeleteSchema = strictObject({
  option: literal(DeleteOptions.Delete),
  deletionMessage: optional(string()),
  comments: optional(string())
})

const pageDeleteNativeSchema = variant("option", [
  pageDeleteNativeMoveSchema,
  pageDeleteNativeDeleteSchema
])

function applyPreflightAuthoringMarker(context: PageActionRequestContext): void {
  if (
    resolveLocalAuthoringMutationMarker(
      context.sessionUserId,
      context.siteSlug,
      context.siteId,
      context.siteId
    )
  ) {
    context.requestContext.localPageMutationActor = true
  }
}

export async function pageCreatePermissionAction(event: RequestEvent) {
  try {
    const context = await resolvePageActionRequestContext(event)
    applyPreflightAuthoringMarker(context)
    const res = await pageCreatePermission(
      { page: event.params.slug ?? "" },
      context.requestContext
    )
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageEditPermissionAction(event: RequestEvent) {
  try {
    const context = await resolvePageActionRequestContext(event)
    applyPreflightAuthoringMarker(context)
    const res = await pageEditPermission(context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageMovePermissionAction(event: RequestEvent) {
  try {
    const context = await resolvePageActionRequestContext(event)
    applyPreflightAuthoringMarker(context)
    const res = await pageMovePermission(context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageDeletePermissionAction(event: RequestEvent) {
  try {
    const context = await resolvePageActionRequestContext(event)
    applyPreflightAuthoringMarker(context)
    const res = await pageDeletePermission(context.requestContext)
    return { res }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pagePreviewAction(event: RequestEvent) {
  const { request, params } = event
  try {
    const { siteId, title, wikitext } = await readActionJson(
      request,
      object({ siteId: number(), title: string(), wikitext: string() })
    )
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "optional"
    })
    const output = await wikidotPagePreview(siteId, title, wikitext, false, {
      ...context.requestContext,
      page: params.slug ?? ""
    })
    return { res: { body: output.body, styles: output.styles } }
  } catch (error) {
    return failForActionError(error)
  }
}

export async function pageEditAction(event: RequestEvent) {
  const { request, params, getClientAddress } = event
  const form = await superValidate(request, valibot(pageEditSchema))
  if (!form.valid) {
    return fail(400, { form })
  }

  const { slug } = params
  const ipAddress = getClientAddress()

  try {
    const {
      siteId,
      pageId,
      lastRevisionId,
      comments,
      wikitext,
      title,
      altTitle,
      tags: tagsStr,
      parent,
      layout,
      lockId,
      lockSecret,
      leaseMode,
      sectionIndex,
      bypassFilter
    } = form.data
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "optional"
    })
    const userId = requirePageMutationUserId(context, siteId)
    const tags = tagsStr.split(" ").filter((tag) => tag.length)
    const lease =
      lockId !== undefined && lockSecret !== undefined
        ? {
            lockId,
            lockSecret,
            mode: (leaseMode ?? "page") as PageEditLockMode,
            sectionIndex: sectionIndex ?? undefined
          }
        : undefined
    const res = lease
      ? await pageSave(
          {
            siteId,
            pageId,
            slug: slug ?? "",
            userId,
            userIpAddr: ipAddress ?? "",
            lastRevisionId,
            revisionComments: comments,
            wikitext,
            title,
            altTitle,
            tags,
            lease,
            bypassFilter: bypassFilter === true
          },
          context.requestContext
        ).then(
          (saved) =>
            saved ??
            latestLeaseSaveResult(siteId, pageId, slug ?? "", context.requestContext)
        )
      : await pageEdit(
          {
            siteId,
            pageId,
            userId,
            userIpAddr: ipAddress,
            slug: slug ?? "",
            lastRevisionId,
            revisionComments: comments,
            wikitext,
            title,
            altTitle,
            tags,
            layout,
            bypassFilter: bypassFilter === true
          },
          context.requestContext
        )
    if (lease?.mode === "page" || (lease === undefined && !pageId)) {
      try {
        await pageDraftRemove(
          {
            siteId,
            userId,
            pageId: pageId > 0 ? pageId : undefined,
            slug: slug ?? ""
          },
          { ...context.requestContext, page: slug }
        )
      } catch {}
    }
    if (!pageId && parent) {
      const createdSlug = (res as { slug?: string }).slug
      if (!createdSlug) {
        throw new Error("Page creation did not return its assigned slug.")
      }
      await pageParentUpdate(siteId, createdSlug, userId, [parent], [], {
        ...context.requestContext,
        page: createdSlug
      })
    }

    const savedSlug =
      typeof (res as { slug?: unknown } | null)?.slug === "string"
        ? (res as { slug: string }).slug
        : (slug ?? "")
    let redirectEffective = false
    if (savedSlug) {
      redirectEffective = await pageRedirectStatus(
        siteId,
        savedSlug,
        context.requestContext
      ).then(
        ({ effective }) => effective,
        () => false
      )
    }

    return { form, res, redirectEffective }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const pageEditSchema = object({
  ...pageMutationBaseSchema,
  title: string(),
  altTitle: string(),
  wikitext: string(),
  tags: string(),
  parent: optional(string()),
  comments: string(),
  layout: optional(nullable(vEnum(Layout))),
  lockId: optional(number()),
  lockSecret: optional(string()),
  leaseMode: optional(picklist(["page", "append", "section"])),
  sectionIndex: optional(nullable(number())),
  bypassFilter: optional(boolean())
})

async function latestLeaseSaveResult(
  siteId: number,
  pageId: number | undefined,
  slug: string,
  requestContext: PageActionRequestContext["requestContext"]
) {
  const page = (await pageGet(siteId, pageId ?? slug, requestContext)) as {
    revision_id?: number
    revision_number?: number
  } | null
  const revisionId = page?.revision_id
  if (revisionId === undefined || !Number.isSafeInteger(revisionId)) {
    throw new Error("savePage target is unavailable")
  }
  return {
    revision_id: revisionId,
    revision_number: page?.revision_number ?? 0,
    lock_recreated: false
  }
}

export async function pageLayoutAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  const form = await superValidate(request, valibot(layoutSchema))
  if (!form.valid) {
    return fail(400, { form })
  }

  const ipAddress = getClientAddress()

  try {
    const { siteId, pageId, layout } = form.data
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    await pageLayout(
      siteId,
      pageId,
      context.sessionUserId,
      ipAddress,
      layout,
      context.requestContext
    )

    return { form }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const layoutSchema = object({
  ...pageMutationBaseSchema,
  layout: nullable(vEnum(Layout))
})

export async function pageThemeAction(event: RequestEvent) {
  const { request, getClientAddress } = event
  const form = await superValidate(request, valibot(pageThemeSchema))
  if (!form.valid) {
    return fail(400, { form })
  }

  const ipAddress = getClientAddress()

  try {
    const { siteId, pageId, themeType, builtinId, externalUrl, customCss } = form.data
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "optional"
    })
    const userId = requirePageMutationUserId(context, siteId)
    const theme =
      themeType === "built_in"
        ? { type: "built_in" as const, id: builtinId ?? 1 }
        : themeType === "external"
          ? { type: "external" as const, url: externalUrl ?? "" }
          : themeType === "custom"
            ? { type: "custom" as const, css: customCss ?? "" }
            : { type: "inherit" as const }
    await pageTheme(siteId, pageId, userId, ipAddress, theme, context.requestContext)

    return { form }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const pageThemeSchema = object({
  siteId: number(),
  pageId: number(),
  themeType: vEnum({
    INHERIT: "inherit",
    BUILT_IN: "built_in",
    EXTERNAL: "external",
    CUSTOM: "custom"
  }),
  builtinId: optional(number()),
  externalUrl: optional(string()),
  customCss: optional(string())
})

export async function pageMoveAction(event: RequestEvent) {
  const { request, params, getClientAddress } = event
  const requestData = await request.formData()
  const isNativeForm =
    request.headers.get("content-type")?.split(";", 1)[0].trim() ===
      "application/x-www-form-urlencoded" && !requestData.has("__superform_json")
  const { slug } = params

  if (isNativeForm) {
    const form = await superValidate(
      Object.fromEntries(requestData),
      valibot(pageMoveNativeSchema)
    )
    if (!form.valid) {
      return fail(400, { form })
    }
    const ipAddress = getClientAddress()

    try {
      const context = await resolvePageActionRequestContext(event, {
        session: "required"
      })
      const requestLocales = getPreloadRequestLocales(request)
      const backendLocales = getPreloadBackendLocales(requestLocales)
      const view = await pageView(
        context.siteId,
        backendLocales,
        { slug: params.slug, extra: params.extra },
        context.sessionToken
      )
      if (view.type !== "found") throw new Error("Page not found.")

      const res = await pageMove(
        {
          siteId: context.siteId,
          pageId: view.data.page.page_id,
          userId: context.sessionUserId,
          userIpAddr: ipAddress,
          slug: slug ?? "",
          lastRevisionId: view.data.page_revision.revision_id,
          newSlug: form.data["new-slug"],
          revisionComments: form.data.comments
        },
        context.requestContext
      )
      return { form, res }
    } catch (error) {
      return failForActionError(error, { form })
    }
  }

  const form = await superValidate(requestData, valibot(pageMoveSchema))
  if (!form.valid) {
    return fail(400, { form })
  }
  const ipAddress = getClientAddress()

  try {
    const { siteId, pageId, lastRevisionId, newSlug, comments } = form.data
    const context = await resolvePageActionRequestContext(event, {
      submittedSiteId: siteId,
      session: "required"
    })
    const res = await pageMove(
      {
        siteId,
        pageId,
        userId: context.sessionUserId,
        userIpAddr: ipAddress,
        slug: slug ?? "",
        lastRevisionId,
        newSlug,
        revisionComments: comments
      },
      context.requestContext
    )
    return { form, res }
  } catch (error) {
    return failForActionError(error, { form })
  }
}

export const pageMoveSchema = object({
  ...pageMutationBaseSchema,
  newSlug: string(),
  comments: string()
})

const pageMoveNativeSchema = strictObject({
  "new-slug": string(),
  comments: string()
})
