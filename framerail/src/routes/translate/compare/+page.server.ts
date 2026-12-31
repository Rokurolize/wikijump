import { parseParallelCompareParams } from "$lib/translate-compare"

export function load({ url }) {
  return {
    params: parseParallelCompareParams(url.searchParams),
    origin: url.origin
  }
}
