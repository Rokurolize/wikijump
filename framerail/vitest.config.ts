import { resolve } from "node:path"

export interface VitestProjectConfig {
  resolve: {
    alias: Record<string, string>
  }
  test: {
    include: string[]
    exclude: string[]
    environment: "node" | "jsdom" | "happy-dom"
    globals: boolean
    pool: "threads" | "forks"
    restoreMocks: boolean
  }
}

const vitestConfig: VitestProjectConfig = {
  resolve: {
    alias: {
      "@wikijump/ftml-components/lib/index.css": resolve(
        "packages/ftml-components/src/styles/index.scss"
      ),
      "@wikijump/ftml-components": resolve("packages/ftml-components/src/index.ts")
    }
  },
  test: {
    include: ["tests/**/*.test.{ts,js}"],
    exclude: ["tests/playwright/**", "tests/**/*.spec.ts", "node_modules/**"],
    environment: "node",
    globals: false,
    pool: "forks",
    restoreMocks: true
  }
}

export default vitestConfig
