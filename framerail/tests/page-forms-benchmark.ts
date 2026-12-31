import { fileURLToPath } from "node:url"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))
const previousWorkingDirectory = process.cwd()
process.chdir(root)
const vite = await createTestViteServer()

const iterations = Number(process.argv[2]) || 500

try {
  const [{ superValidate }, { valibot }, { buildPageForms }] = await Promise.all([
    vite.ssrLoadModule("sveltekit-superforms"),
    vite.ssrLoadModule("sveltekit-superforms/adapters"),
    vite.ssrLoadModule("/src/lib/server/load/page/page-forms.ts")
  ])
  const pageEditActions = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page-edit-actions.ts"
  )
  const pageFileActions = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page-file-actions.ts"
  )
  const pageRelationActions = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page-relation-actions.ts"
  )
  const pageRevisionActions = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page-revision-actions.ts"
  )
  const pageLockActions = await vite.ssrLoadModule(
    "/src/lib/server/load/page/page-lock-actions.ts"
  )
  const { buildPageLoadData } = await vite.ssrLoadModule(
    "/src/lib/server/load/page-data.ts"
  )

  const buildReferenceForms = async (request: Request) => {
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
      superValidate(request, valibot(pageEditActions.pageDeleteSchema)),
      superValidate(request, valibot(pageEditActions.pageEditSchema)),
      superValidate(request, valibot(pageFileActions.pageFileUploadSchema)),
      superValidate(request, valibot(pageFileActions.pageFileEditSchema)),
      superValidate(request, valibot(pageFileActions.pageFileMoveSchema)),
      superValidate(request, valibot(pageFileActions.pageFileRestoreSchema)),
      superValidate(request, valibot(pageEditActions.layoutSchema)),
      superValidate(request, valibot(pageEditActions.pageMoveSchema)),
      superValidate(request, valibot(pageRelationActions.pageParentFormSchema)),
      superValidate(request, valibot(pageEditActions.pageThemeSchema)),
      superValidate(request, valibot(pageLockActions.pageLockSchema)),
      superValidate(request, valibot(pageRevisionActions.pageRestoreSchema))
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

  const measureMeanMs = async (callback: () => Promise<unknown>) => {
    const start = performance.now()
    for (let index = 0; index < iterations; index++) await callback()
    return Number(((performance.now() - start) / iterations).toFixed(5))
  }
  const median = (values: number[]) => {
    const sorted = [...values].sort((left, right) => left - right)
    return sorted[Math.floor(sorted.length / 2)]
  }

  const request = () => new Request("https://wikijump.test/example")
  const anonymousContext = { edit: false, hasUserSession: false }
  const benchmarkRequest = request()
  const buildBefore = () => buildReferenceForms(benchmarkRequest)
  const buildAfter = () => buildPageForms(benchmarkRequest, anonymousContext)
  for (let index = 0; index < 20; index++) {
    await buildBefore()
    await buildAfter()
  }
  const latencyRounds = 5
  const beforeSamples: number[] = []
  const afterSamples: number[] = []
  for (let round = 0; round < latencyRounds; round++) {
    if (round % 2 === 0) {
      beforeSamples.push(await measureMeanMs(buildBefore))
      afterSamples.push(await measureMeanMs(buildAfter))
    } else {
      afterSamples.push(await measureMeanMs(buildAfter))
      beforeSamples.push(await measureMeanMs(buildBefore))
    }
  }
  const beforeMedianMs = median(beforeSamples)
  const afterMedianMs = median(afterSamples)

  const referenceForms = await buildReferenceForms(request())
  const cachedForms = await buildPageForms(request())
  const anonymousForms = await buildPageForms(request(), anonymousContext)
  const editForms = await buildPageForms(request(), {
    edit: true,
    hasUserSession: false
  })
  const authenticatedForms = await buildPageForms(request(), {
    edit: false,
    hasUserSession: true
  })
  const byteLength = (value: unknown) => Buffer.byteLength(JSON.stringify(value), "utf8")
  const parentData = {
    site: { site_id: 17, slug: "test", locale: "en" },
    site_settings: {},
    promoted_sites: [],
    site_file_domain: "files.test",
    license_name: "CC BY-SA",
    license_url: "https://example.test/license",
    license_kind: "standard",
    license_html: null,
    user_session: null,
    locales: ["en"]
  }
  const viewData = {
    view: "found",
    options: { edit: false, debug: false, no_render: false },
    compiled_body_html: "<p>body</p>",
    compiled_body_styles: [],
    compiled_top_bar_html: null,
    compiled_side_bar_html: null,
    theme: { type: "inherit" },
    meta_tags: []
  }
  const minimalLoadDataBytes = (forms: unknown) =>
    byteLength(buildPageLoadData(parentData, viewData, forms))
  const beforeBytes = byteLength(referenceForms)
  const beforeMinimalLoadDataBytes = minimalLoadDataBytes(referenceForms)
  const sizeRows = Object.entries({
    anonymousReadonly: anonymousForms,
    authenticatedReadonly: authenticatedForms,
    directEditPreserved: editForms
  }).map(([scenario, forms]) => {
    const bytes = byteLength(forms)
    const loadDataBytes = minimalLoadDataBytes(forms)
    return {
      scenario,
      keys: Object.keys(forms).sort(),
      bytes,
      savedBytes: beforeBytes - bytes,
      savedPercent: Number((((beforeBytes - bytes) / beforeBytes) * 100).toFixed(2)),
      minimalLoadDataBytes: loadDataBytes,
      minimalLoadDataSavedBytes: beforeMinimalLoadDataBytes - loadDataBytes,
      minimalLoadDataSavedPercent: Number(
        (
          ((beforeMinimalLoadDataBytes - loadDataBytes) / beforeMinimalLoadDataBytes) *
          100
        ).toFixed(2)
      )
    }
  })

  console.log(
    JSON.stringify({
      iterations,
      latencyRounds,
      beforeMedianMs,
      afterMedianMs,
      beforeSamples,
      afterSamples,
      latencyReductionPercent: Number(
        (((beforeMedianMs - afterMedianMs) / beforeMedianMs) * 100).toFixed(2)
      ),
      beforeBytes,
      cachedFullFormsMatchReference:
        JSON.stringify(cachedForms) === JSON.stringify(referenceForms),
      sizes: sizeRows
    })
  )
} finally {
  await vite.close()
  process.chdir(previousWorkingDirectory)
}
