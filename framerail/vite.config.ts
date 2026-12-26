import pkg from "./package.json" with { type: "json" }

import { sveltekit } from "@sveltejs/kit/vite"
import { execSync } from "child_process"
import { rmSync } from "fs"
import { tmpdir } from "os"
import { resolve } from "path"

import type { UserConfig } from "vite"

import { svelteDocsPlugin } from "./src/lib/component/showcase/vite-plugin-svelte-docs.ts"
import svelteKitOptions, { FONT_ASSET_VERSION } from "./sveltekit-options.ts"

const pnpmVersion = pkg.packageManager?.startsWith("pnpm@")
  ? pkg.packageManager.slice("pnpm@".length)
  : null

let frontendGitCommit: string | null = process.env.WIKIJUMP_GIT_COMMIT || null
if (!frontendGitCommit) {
  try {
    frontendGitCommit =
      execSync("git rev-parse HEAD", { encoding: "utf8" }).trim() || null
  } catch {
    frontendGitCommit = null
  }
}

const testCacheDir =
  process.env.NODE_TEST_CONTEXT ||
  process.env.FRAMERAIL_VITE_TEST_CACHE ||
  process.env.FRAMERAIL_SHARED_VITE_SERVER
    ? resolve(tmpdir(), `wikijump-framerail-vite-test-${process.pid}`)
    : null

if (testCacheDir) {
  let cleaned = false
  const cleanup = () => {
    if (cleaned) return
    cleaned = true
    rmSync(testCacheDir, { recursive: true, force: true })
  }
  process.once("exit", cleanup)
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) {
    process.once(signal, () => {
      cleanup()
      process.kill(process.pid, signal)
    })
  }
}

const config: UserConfig = {
  ...(testCacheDir ? { cacheDir: testCacheDir } : {}),
  css: {
    preprocessorOptions: {
      scss: {
        additionalData: `$font-version: "${FONT_ASSET_VERSION}";\n`
      }
    }
  },
  server: {
    host: "::",
    port: 3393,
    strictPort: true,

    allowedHosts: true
  },
  resolve: {
    alias: {
      "@wikijump/ftml-components/lib/index.css": resolve(
        "packages/ftml-components/src/styles/index.scss"
      ),
      "@wikijump/ftml-components": resolve("packages/ftml-components/src/index.ts")
    }
  },
  plugins: [svelteDocsPlugin(), sveltekit(svelteKitOptions)],
  define: {
    serverInfo: {
      pnpmVersion,
      frontendGitCommit,
      frontendName: pkg.name ?? null,
      frontendVersion: pkg.version ?? null,
      frontendDescription: pkg.description ?? null,
      frontendRepository: pkg.repository ?? null,
      frontendLicense: pkg.license ?? null
    }
  }
}

export default config
