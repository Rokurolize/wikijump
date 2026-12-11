<script lang="ts">
  import { resolve } from "$app/paths"
  import {
    parseCompatibilityNewMessagePrefill,
    parseCompatibilityNewMessageTarget
  } from "$lib/wikidot/private-message-destination.js"
  import ComposeForm from "../../../(native)/[x+2d]/messages/ComposeForm.svelte"
  import { onMount } from "svelte"

  import type { PageProps } from "./$types"

  let { data, form }: PageProps = $props()

  let signInHref = $state(resolve("-/login"))
  let recipient = $state<string | null>(null)
  let subject = $state("")
  let wikitext = $state("")
  let recipientFailed = $state(false)

  const interpretRecipient = async () => {
    const prefill = parseCompatibilityNewMessagePrefill(
      window.location.hash,
      window.location.search
    )
    subject = prefill.subject
    wikitext = prefill.body
    const target = parseCompatibilityNewMessageTarget(window.location.hash)
    if (target === null) return

    const query =
      target.kind === "userId"
        ? `userId=${target.userId}`
        : `username=${encodeURIComponent(target.username)}`

    try {
      const response = await fetch(
        `${resolve("-/messages/compose/recipient")}?${query}`,
        { headers: { accept: "application/json" } }
      )
      if (!response.ok) throw new Error("Recipient lookup failed")
      const outcome = (await response.json()) as { recipient?: unknown }
      if (typeof outcome.recipient !== "string" || outcome.recipient.length === 0) {
        throw new Error("Recipient lookup returned no identity")
      }
      recipient = outcome.recipient
    } catch {
      recipientFailed = true
    }
  }

  onMount(() => {
    const returnTarget = `${window.location.pathname}${window.location.search}${window.location.hash}`
    signInHref = `${resolve("-/login")}?return=${encodeURIComponent(returnTarget)}`
    if (data.user_session) void interpretRecipient()
  })
</script>

<div id="page-content">
  {#if !data.user_session}
    <div class="col-md-12">
      <div class="col-lg-6 col-lg-offset-3">
        <div style:text-align="center">
          <div class="alert alert-info" style:font-size="30px" style:font-weight="200">
            To access account preferences and settings you should have a valid Wikidot
            account.
          </div>
          <div class="form-group">
            <div class="buttons">
              <a
                class="btn btn-primary btn-lg"
                style:width="100%"
                href={signInHref}
                data-action="account-messages-sign-in"
              >
                <i class="icon-signin" aria-hidden="true"></i> Sign in
              </a>
              <div class="help-block">if you already have a Wikidot account</div>
            </div>
          </div>
        </div>
      </div>
    </div>
  {:else}
    <h1>{data.internationalization?.["private-messages.compose"]}</h1>
    {#if recipient !== null}
      <ComposeForm
        {data}
        {form}
        {recipient}
        {subject}
        {wikitext}
        replyTo=""
        composeKey={data.composeKey}
      />
    {:else if recipientFailed}
      <p class="error-block" role="alert">
        {data.internationalization?.["private-messages.error-recipient-missing"]}
      </p>
    {/if}
  {/if}
</div>
