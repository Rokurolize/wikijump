<script lang="ts">
  import { setContext } from "svelte"

  import AppLayout from "../src/routes/(app)/+layout.svelte"

  let { pageData }: { pageData: Record<string, unknown> } = $props()

  const url = new URL("https://wikijump.test/scp-173")

  setContext("__request__", {
    page: {
      get data() {
        return pageData
      },
      error: null,
      form: null,
      params: {},
      route: { id: "/(app)/[slug]/[...extra]" },
      shallow: false,
      state: {},
      status: 200,
      url
    },
    url,
    params: {},
    route: { id: "/(app)/[slug]/[...extra]" },
    cookies: { get: () => undefined },
    locals: {},
    setHeaders: () => {},
    fetch: () => Promise.reject(new Error("unexpected fetch"))
  })
</script>

<AppLayout>
  <p>Article body</p>
</AppLayout>
