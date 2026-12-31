import {
  layoutSchema,
  pageDeleteSchema,
  pageEditSchema,
  pageMoveSchema,
  pageThemeSchema
} from "$lib/server/load/page/page-edit-actions"
import {
  pageFileEditSchema,
  pageFileMoveSchema,
  pageFileRestoreSchema,
  pageFileUploadSchema
} from "$lib/server/load/page/page-file-actions"
import { pageParentFormSchema } from "$lib/server/load/page/page-relation-actions"
import { pageRestoreSchema } from "$lib/server/load/page/page-revision-actions"
import { pageLockSchema } from "$lib/server/load/page/page-lock-actions"
import { superValidate } from "sveltekit-superforms"
import { valibot } from "sveltekit-superforms/adapters"

import type { PageView } from "$lib/server/deepwell/views"

const buildArticlePageForms = async (request: Request) => {
  const [
    pageDeleteForm,
    pageEditForm,
    fileUploadForm,
    fileEditForm,
    fileMoveForm,
    fileRestoreForm,
    layoutForm,
    pageMoveForm,
    pageParentForm,
    pageThemeForm,
    pageLockForm,
    pageRestoreForm
  ] = await Promise.all([
    superValidate(request, valibot(pageDeleteSchema)),
    superValidate(request, valibot(pageEditSchema)),
    superValidate(request, valibot(pageFileUploadSchema)),
    superValidate(request, valibot(pageFileEditSchema)),
    superValidate(request, valibot(pageFileMoveSchema)),
    superValidate(request, valibot(pageFileRestoreSchema)),
    superValidate(request, valibot(layoutSchema)),
    superValidate(request, valibot(pageMoveSchema)),
    superValidate(request, valibot(pageParentFormSchema)),
    superValidate(request, valibot(pageThemeSchema)),
    superValidate(request, valibot(pageLockSchema)),
    superValidate(request, valibot(pageRestoreSchema))
  ])

  return {
    pageDeleteForm,
    pageEditForm,
    fileUploadForm,
    fileEditForm,
    fileMoveForm,
    fileRestoreForm,
    layoutForm,
    pageMoveForm,
    pageParentForm,
    pageThemeForm,
    pageLockForm,
    pageRestoreForm
  }
}

type ArticlePageForms = Awaited<ReturnType<typeof buildArticlePageForms>>

export interface PageFormsContext {
  edit: boolean
  hasUserSession: boolean
  pageLockCanEdit?: boolean | null
}

export const projectArticlePageForms = (
  forms: ArticlePageForms,
  { edit, hasUserSession, pageLockCanEdit }: PageFormsContext
): ArticlePageForms => {
  const projected: Partial<ArticlePageForms> = {
    pageEditForm: forms.pageEditForm
  }

  if (edit) return forms

  projected.fileUploadForm = forms.fileUploadForm
  projected.fileEditForm = forms.fileEditForm
  projected.fileMoveForm = forms.fileMoveForm
  projected.fileRestoreForm = forms.fileRestoreForm
  projected.layoutForm = forms.layoutForm

  if (hasUserSession) {
    projected.pageDeleteForm = forms.pageDeleteForm
    projected.pageMoveForm = forms.pageMoveForm
    if (pageLockCanEdit !== false) {
      projected.pageParentForm = forms.pageParentForm
      projected.pageLockForm = forms.pageLockForm
    }
  }

  return projected as ArticlePageForms
}

let articleGetForms: Promise<ArticlePageForms> | null = null

const buildArticleGetForms = (request: Request): Promise<ArticlePageForms> => {
  articleGetForms ??= buildArticlePageForms(request)
  return articleGetForms
}

export const buildPageForms = (
  request: Request,
  context?: PageFormsContext
): ReturnType<typeof buildArticlePageForms> => {
  if (new URL(request.url).pathname.startsWith("/printer--friendly/")) {
    return Promise.resolve({} as ArticlePageForms)
  }
  if (request.method !== "GET") return buildArticlePageForms(request)
  const forms = buildArticleGetForms(request)
  if (!context) return forms
  return forms.then((value) => projectArticlePageForms(value, context))
}

export const buildPageErrorForms = async (request: Request, response: PageView) => {
  const [pageEditForm, pageRestoreForm] = await Promise.all([
    superValidate(request, valibot(pageEditSchema)),
    superValidate(request, valibot(pageRestoreSchema))
  ])
  if (response.type === "missing" && response.data.new_page_wikitext !== null) {
    pageEditForm.data.wikitext = response.data.new_page_wikitext
  }

  return {
    pageEditForm,
    pageRestoreForm
  }
}
