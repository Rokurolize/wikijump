import { deserialize } from "$app/forms"
import { errorPopupState } from "$lib/layout/stores.svelte"

export interface ChildPage {
  page_id: number
  slug: string
  title: string
}

export interface ChildTreeNode extends ChildPage {
  children: ChildTreeNode[]
}

export async function fetchChildren(
  fetchFn: typeof fetch,
  pageId: number | undefined,
  slug: string | undefined
): Promise<ChildPage[] | null> {
  const res = await fetchFn(`?/childrenGet`, {
    method: "POST",
    body: JSON.stringify({ pageId, slug })
  }).then((response) => response.text())

  const result = deserialize<
    { res: ChildPage[] },
    { message: string; code: string; data: Record<string, unknown> }
  >(res)

  if (result.type === "failure" && result.data?.message) {
    errorPopupState.current = {
      state: true,
      message: result.data.message,
      data: result.data.data
    }
    return null
  }

  if (result.type === "success" && Array.isArray(result.data?.res)) {
    return result.data.res
  }

  return null
}

export async function fetchChildrenTree(
  fetchFn: typeof fetch,
  pageId: number | undefined,
  slug: string | undefined
): Promise<ChildTreeNode[] | null> {
  try {
    const res = await fetchFn(`?/childrenTree`, {
      method: "POST",
      body: JSON.stringify({ pageId, slug })
    }).then((response) => response.text())

    const result = deserialize<
      { res: { children?: ChildTreeNode[] } },
      { message: string; code: string; data: Record<string, unknown> }
    >(res)

    if (result.type === "success" && Array.isArray(result.data?.res?.children)) {
      return result.data.res.children
    }
  } catch {
    // Fall back to direct children fetch below.
  }

  const flat = await fetchChildren(fetchFn, pageId, slug)
  return flat ? flat.map((child) => ({ ...child, children: [] })) : null
}
