<script lang="ts">
  import Page from "./PageView.svelte"

  import type { userEditSchema } from "$lib/server/load/user"
  import type { PageProps } from "./$types"
  import type { InferOutput } from "valibot"

  let { data }: PageProps = $props()

  const userData: InferOutput<typeof userEditSchema> = $derived({
    expectedUserRevision: data.user?.revision ?? 0,
    name: data.user?.name ?? "",
    realName: data.user?.real_name ?? "",
    email: data.user?.email ?? "",
    pronouns: data.user?.pronouns ?? "",
    birthday: data.user?.birthday ?? "",
    location: data.user?.location ?? "",
    website: data.user?.website ?? "",
    userPage: data.user?.user_page ?? "",
    biography: data.user?.biography ?? "",
    locales: data.user?.locales?.join(" ") ?? ""
  })
</script>

<Page {data} {userData} />
