import type { PreloadData, WikidotPageSnapshotView } from "$lib/server/deepwell/views"
import type { SiteModel } from "$lib/types"

export type CanonicalViewDataFields = {
  site?: { locale?: SiteModel["locale"] }
  license_name?: PreloadData["license_name"]
  license_url?: PreloadData["license_url"]
  license_kind?: PreloadData["license_kind"]
  license_html?: PreloadData["license_html"]
  wikidot_snapshot?: {
    source_site?: WikidotPageSnapshotView["source_site"]
  } | null
}

type CanonicalViewErrorFields = {
  status?: number
  message?: string
  html?: string
}

export type CanonicalViewInput =
  (CanonicalViewDataFields & CanonicalViewErrorFields) | null | undefined

type NullishViewData = null | undefined

type FallbackViewData<P> =
  NonNullable<P> | (Extract<P, NullishViewData> extends never ? never : null)

export type ResolvedCanonicalViewData<E, P> =
  | NonNullable<E>
  | (Extract<E, NullishViewData> extends never ? never : FallbackViewData<P>)

export type CanonicalViewMetadata<T> = {
  viewData: T
  locale: SiteModel["locale"] | undefined
  licenseName: PreloadData["license_name"] | undefined
  licenseUrl: PreloadData["license_url"] | undefined
  licenseKind: PreloadData["license_kind"] | undefined
  licenseHtml: PreloadData["license_html"] | undefined
  sourceSite: WikidotPageSnapshotView["source_site"] | undefined
}

export function resolveCanonicalViewData<
  E extends CanonicalViewInput,
  P extends CanonicalViewInput
>(errorData: E, pageData: P): ResolvedCanonicalViewData<E, P>
export function resolveCanonicalViewData(
  errorData: CanonicalViewInput,
  pageData: CanonicalViewInput
) {
  return errorData ?? pageData ?? null
}

export function resolveCanonicalViewMetadata<
  E extends CanonicalViewInput,
  P extends CanonicalViewInput
>(errorData: E, pageData: P): CanonicalViewMetadata<ResolvedCanonicalViewData<E, P>>
export function resolveCanonicalViewMetadata(
  errorData: CanonicalViewInput,
  pageData: CanonicalViewInput
) {
  const viewData = resolveCanonicalViewData(errorData, pageData)
  return {
    viewData,
    locale: viewData?.site?.locale,
    licenseName: viewData?.license_name,
    licenseUrl: viewData?.license_url,
    licenseKind: viewData?.license_kind,
    licenseHtml: viewData?.license_html,
    sourceSite: viewData?.wikidot_snapshot?.source_site
  }
}
