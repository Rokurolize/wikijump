import { status, type InstanceStatus } from "$lib/server/deepwell"

export async function load() {
  try {
    const health = await status()
    return { health, error: null as string | null }
  } catch (err) {
    const fallback: InstanceStatus = {
      ok: false,
      postgres: { ok: false, version: null, error: "Deepwell unreachable" },
      redis: {
        ok: false,
        server_name: null,
        redis_version: null,
        valkey_version: null,
        error: "Deepwell unreachable"
      },
      s3: {
        ok: false,
        probe_key: "",
        status_code: null,
        error: "Deepwell unreachable"
      }
    }
    return {
      health: fallback,
      error: err instanceof Error ? err.message : "Failed to query instance status"
    }
  }
}
