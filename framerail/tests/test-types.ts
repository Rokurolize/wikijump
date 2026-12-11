import type { ViteDevServer } from "vite"

export type SsrModule = Awaited<ReturnType<ViteDevServer["ssrLoadModule"]>>
export type SsrModuleExport = SsrModule[string]
