<script lang="ts">
  import { resolve } from "$app/paths"
  import { formatAuditEventSummary } from "$lib/admin/member-management"

  import type { AuditEventView } from "$lib/server/deepwell/audit"
  import type { PageProps } from "./$types"

  let { data }: { data: PageProps["data"] } = $props()

  type AuditLabelKey =
    | "admin-audit.heading"
    | "admin-audit.empty"
    | "admin-audit.event"
    | "admin-audit.time"
    | "admin-audit.actor"
    | "admin-audit.subject"
    | "admin-audit.site"
    | "admin-audit.page"
    | "admin-audit.ip-address"
    | "admin-audit.metadata"
    | "admin-audit.redacted"
    | "admin-audit.filter-event-type"
    | "admin-audit.apply-filter"
    | "admin-audit.clear-filter"
    | "admin-audit.next"
    | "admin-audit.monitors-heading"
    | "admin-audit.monitor-name"
    | "admin-audit.monitor-event-type"
    | "admin-audit.monitor-event-prefix"
    | "admin-audit.monitor-save"
    | "admin-audit.monitor-delete"
    | "admin-audit.monitor-apply"
    | "admin-audit.monitors-empty"

  function label(key: AuditLabelKey): string {
    return data.internationalization[key] ?? key
  }

  function metadataText(event: AuditEventView): string {
    if (event.metadata === null) return label("admin-audit.redacted")
    const text = JSON.stringify(event.metadata)
    return text === "{}" ? "—" : text
  }

  function monitorParams(query: {
    event_type?: string
    event_type_prefix?: string
  }): string {
    const params: string[][] = []
    if (typeof query.event_type === "string") {
      params.push(["auditEventType", query.event_type])
    }
    if (typeof query.event_type_prefix === "string") {
      params.push(["auditEventTypePrefix", query.event_type_prefix])
    }
    const suffix = params
      .map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(value)}`)
      .join("&")
    return suffix ? `?${suffix}` : ""
  }

  const auditEvents = $derived(data.auditEvents)
  const auditMonitors = $derived(data.auditMonitors ?? [])
  const auditQuery = $derived(data.auditQuery)
  const currentEventType = $derived(auditQuery?.event_type ?? "")
  const currentEventTypePrefix = $derived(auditQuery?.event_type_prefix ?? "")
</script>

{#if auditEvents}
  <section id="audit-log-settings" class="admin-section">
    <div class="page-header"><h2>{label("admin-audit.heading")}</h2></div>

    <form class="audit-filter-form" method="GET">
      <label for="audit-event-type">{label("admin-audit.filter-event-type")}</label>
      <input
        id="audit-event-type"
        name="auditEventType"
        type="text"
        value={currentEventType}
        placeholder="page.edit"
      />
      <input
        name="auditEventTypePrefix"
        type="text"
        value={currentEventTypePrefix}
        placeholder="page."
      />
      <button class="btn btn-primary btn-small" type="submit">
        {label("admin-audit.apply-filter")}
      </button>
      <a class="btn btn-small" href={resolve("-/admin")}>
        {label("admin-audit.clear-filter")}
      </a>
    </form>

    {#if auditEvents.events.length === 0}
      <p>{label("admin-audit.empty")}</p>
    {:else}
      <div class="audit-table-wrapper">
        <table class="audit-table">
          <thead>
            <tr>
              <th>{label("admin-audit.event")}</th>
              <th>{label("admin-audit.time")}</th>
              <th>{label("admin-audit.actor")}</th>
              <th>{label("admin-audit.subject")}</th>
              <th>{label("admin-audit.site")}</th>
              <th>{label("admin-audit.page")}</th>
              {#if data.isPlatformStaff}
                <th>{label("admin-audit.ip-address")}</th>
              {/if}
              <th>{label("admin-audit.metadata")}</th>
            </tr>
          </thead>
          <tbody>
            {#each auditEvents.events as event (event.event_id)}
              <tr data-audit-event-id={event.event_id}>
                <td>
                  <code>{event.event_type}</code>
                  {#if formatAuditEventSummary(event.event_type)}
                    <div class="audit-event-summary">
                      {formatAuditEventSummary(event.event_type)}
                    </div>
                  {/if}
                </td>
                <td><time datetime={event.created_at}>{event.created_at}</time></td>
                <td>{event.actor_user_id ?? "—"}</td>
                <td>{event.subject_user_id ?? "—"}</td>
                <td>{event.site_id ?? "—"}</td>
                <td>{event.page_id ?? "—"}</td>
                {#if data.isPlatformStaff}
                  <td>{event.ip_address ?? "—"}</td>
                {/if}
                <td>
                  <code class="audit-metadata">{metadataText(event)}</code>
                  {#if event.metadata_redacted}
                    <span class="audit-redacted">
                      {label("admin-audit.redacted")}: {event.redacted_fields.join(", ")}
                    </span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      {#if auditEvents.next_cursor !== null}
        <p>
          <a
            href="{resolve(
              '-/admin'
            )}?auditCursor={auditEvents.next_cursor}{currentEventType
              ? `&auditEventType=${encodeURIComponent(currentEventType)}`
              : ''}{currentEventTypePrefix
              ? `&auditEventTypePrefix=${encodeURIComponent(currentEventTypePrefix)}`
              : ''}"
          >
            {label("admin-audit.next")}
          </a>
        </p>
      {/if}
    {/if}

    <h3>{label("admin-audit.monitors-heading")}</h3>
    <form class="audit-monitor-form" action="?/auditMonitorCreate" method="POST">
      <input name="siteId" type="hidden" value={data.site.site_id} />
      <label for="audit-monitor-name">{label("admin-audit.monitor-name")}</label>
      <input id="audit-monitor-name" name="name" type="text" maxlength="100" required />
      <label for="audit-monitor-event-type">
        {label("admin-audit.monitor-event-type")}
      </label>
      <input id="audit-monitor-event-type" name="eventType" type="text" />
      <label for="audit-monitor-event-prefix">
        {label("admin-audit.monitor-event-prefix")}
      </label>
      <input id="audit-monitor-event-prefix" name="eventTypePrefix" type="text" />
      <button class="btn btn-primary btn-small" type="submit">
        {label("admin-audit.monitor-save")}
      </button>
    </form>

    {#if auditMonitors.length === 0}
      <p>{label("admin-audit.monitors-empty")}</p>
    {:else}
      <ul class="audit-monitor-list">
        {#each auditMonitors as monitor (monitor.monitor_id)}
          <li data-audit-monitor-id={monitor.monitor_id}>
            <strong>{monitor.name}</strong>
            <code>{JSON.stringify(monitor.query)}</code>
            <a href="{resolve('-/admin')}{monitorParams(monitor.query)}">
              {label("admin-audit.monitor-apply")}
            </a>
            <form action="?/auditMonitorDelete" method="POST">
              <input name="siteId" type="hidden" value={data.site.site_id} />
              <input name="monitorId" type="hidden" value={monitor.monitor_id} />
              <button class="btn btn-danger btn-small" type="submit">
                {label("admin-audit.monitor-delete")}
              </button>
            </form>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

<style>
  .audit-filter-form,
  .audit-monitor-form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
    margin-bottom: 1rem;
  }

  .audit-table-wrapper {
    overflow-x: auto;
  }

  .audit-table {
    width: 100%;
    border-collapse: collapse;
  }

  .audit-table th,
  .audit-table td {
    padding: 0.5rem;
    vertical-align: top;
    text-align: left;
    border-bottom: 1px solid #ccc;
  }

  .audit-metadata {
    display: block;
    max-width: 34rem;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .audit-redacted {
    font-size: 0.875em;
    color: #666;
  }

  .audit-monitor-list {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding-left: 1.25rem;
  }

  .audit-monitor-list li {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }
</style>
