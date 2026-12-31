import assert from "node:assert/strict"
import { statSync } from "node:fs"
import net from "node:net"
import { registerHooks } from "node:module"
import { after, afterEach, before, beforeEach, describe, it } from "node:test"
import { fileURLToPath, pathToFileURL } from "node:url"

import { safeParse } from "valibot"

import type { JSONRPCParams } from "json-rpc-2.0"
import type { GenericSchema } from "valibot"

import {
  DEEPWELL_NOT_AUTHENTICATED,
  DEEPWELL_PERMISSION_DENIED,
  DEEPWELL_RATE_LIMITED,
  DEEPWELL_SESSION_INVALID
} from "../src/lib/server/deepwell/public-error.ts"
import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

const SITE_ID = 31
const CATEGORY_ID = 47
const SESSION_TOKEN = "coverage-admin-session"
const CLIENT_IP = "192.0.2.41"

type RpcCall = {
  method: string
  params: JSONRPCParams
  context: unknown
}

type ClientHandler = (method: string, params: never, context: never) => unknown

type TestForm = {
  valid: boolean
  data: Record<string, unknown>
  posted: boolean
  errors: Record<string, string[]>
}

type ActionEvent = {
  request: Request
  cookies: { get: (name: string) => string | undefined }
  getClientAddress: () => string
}

type ActionResult = {
  status?: number
  data?: Record<string, unknown>
  form?: unknown
  [key: string]: unknown
}

type AdminAction = (event: ActionEvent) => Promise<ActionResult>

type RouteHandler = (event: {
  request: Request
  locals: Record<string, unknown>
  getClientAddress: () => string
  url?: URL
}) => Promise<Response>

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

const superformsUrl = dataModule(`
export default class TestSvelteComponent {}
export const fail = (status, data) => ({ status, data })
export const withFiles = (value) => value
export const superValidate = (...args) =>
  globalThis.__cacheViewsAdminCoverage.superValidate(args)
`)

const adaptersUrl = dataModule("export const valibot = (schema) => schema")

const numberFields = new Set([
  "siteId",
  "categoryId",
  "expectedSettingsRevision",
  "templatePageId",
  "builtinId"
])
const booleanFields = new Set(["inherit", "enabled"])

const superValidateForm = async (args: unknown[]): Promise<TestForm> => {
  const schema = args[args.length - 1] as GenericSchema
  const input: Record<string, unknown> = {}
  const first = args[0]
  if (first instanceof Request) {
    const formData = await first.formData()
    for (const [name, raw] of formData.entries()) {
      if (typeof raw !== "string") continue
      const converted = numberFields.has(name)
        ? raw === ""
          ? null
          : Number(raw)
        : booleanFields.has(name)
          ? raw === "true"
          : raw
      if (Object.hasOwn(input, name)) {
        const existing = input[name]
        input[name] = Array.isArray(existing)
          ? [...existing, converted]
          : [existing, converted]
      } else {
        input[name] = converted
      }
    }
  }
  const parsed = safeParse(schema, input)
  return {
    valid: parsed.success,
    data: parsed.success ? (parsed.output as Record<string, unknown>) : { ...input },
    posted: true,
    errors: {}
  }
}

const redisBulk = (value: string) => `$${Buffer.byteLength(value)}\r\n${value}\r\n`
const redisArray = (...values: string[]) =>
  `*${values.length}\r\n${values.map(redisBulk).join("")}`

const waitFor = async (condition: () => boolean, message: string, timeoutMs = 2500) => {
  const started = performance.now()
  while (!condition()) {
    if (performance.now() - started > timeoutMs) throw new Error(message)
    await new Promise((resolve) => setTimeout(resolve, 10))
  }
}

const listen = async (
  onSocket: (socket: net.Socket) => void = () => {}
): Promise<{ port: number; close: () => Promise<void> }> => {
  const sockets = new Set<net.Socket>()
  const server = net.createServer((socket) => {
    sockets.add(socket)
    socket.on("close", () => sockets.delete(socket))
    onSocket(socket)
  })
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()))
  const address = server.address() as net.AddressInfo
  assert.equal(typeof address, "object")
  return {
    port: address.port,
    close: async () => {
      for (const socket of sockets) socket.destroy()
      await new Promise<void>((resolve, reject) => {
        server.close((error) => (error ? reject(error) : resolve()))
      })
    }
  }
}

interface FakeRedisSocket {
  destroyed: boolean
  write: (
    data: string,
    encoding: string,
    callback?: (error?: Error | null) => void
  ) => boolean
  destroy: () => FakeRedisSocket
}

const createFakeSocket = (
  onWrite: (command: string, socket: FakeRedisSocket) => void
): FakeRedisSocket => {
  const socket: FakeRedisSocket = {
    destroyed: false,
    write(command, _encoding, callback) {
      onWrite(command, socket)
      callback?.(null)
      return true
    },
    destroy() {
      socket.destroyed = true
      return socket
    }
  }
  return socket
}

const actionEvent = (
  fields: Record<string, unknown>,
  token: string | undefined | null = SESSION_TOKEN,
  headers: Record<string, string> = {
    "X-Wikijump-Site-Id": String(SITE_ID),
    "X-Wikijump-Site-Slug": "test"
  }
): ActionEvent => {
  const data = new FormData()
  for (const [name, value] of Object.entries(fields)) {
    if (Array.isArray(value)) {
      for (const entry of value) data.append(name, String(entry))
    } else if (value !== undefined) {
      data.set(name, String(value))
    }
  }
  return {
    request: new Request("https://wikijump.test/--/admin", {
      method: "POST",
      body: data,
      headers
    }),
    cookies: {
      get: (name: string) =>
        name === "wikijump_token" && token !== null ? token : undefined
    },
    getClientAddress: () => CLIENT_IP
  }
}

const libraryRoot = fileURLToPath(new URL("../src/lib/", import.meta.url))
const sourceRoot = fileURLToPath(new URL("../src/", import.meta.url))
const freshQuery = "?ds52Fresh=1"

const resolveSourceFile = (base: string): string | null => {
  const candidates = [
    base,
    `${base}.ts`,
    `${base}/index.ts`,
    ...(base.endsWith(".js") ? [`${base.slice(0, -".js".length)}.ts`] : [])
  ]
  for (const candidate of candidates) {
    if (statSync(candidate, { throwIfNoEntry: false })?.isFile()) {
      return pathToFileURL(candidate).href
    }
  }
  return null
}

describe("cache, views, and admin route coverage", () => {
  let moduleHooks: ReturnType<typeof registerPageActionModuleHooks> | undefined
  let overrideHooks: ReturnType<typeof registerHooks> | undefined

  const registerFreshHooks = () => {
    moduleHooks = registerPageActionModuleHooks()
    overrideHooks = registerHooks({
      resolve(specifier, context, nextResolve) {
        if (specifier === "sveltekit-superforms") {
          return { url: superformsUrl, shortCircuit: true }
        }
        if (specifier === "sveltekit-superforms/adapters") {
          return { url: adaptersUrl, shortCircuit: true }
        }
        if (
          specifier.startsWith(".") &&
          context.parentURL?.startsWith("file:") &&
          context.parentURL.includes(freshQuery)
        ) {
          const parentPath = fileURLToPath(context.parentURL.split("?")[0])
          if (parentPath.startsWith(sourceRoot)) {
            const base = fileURLToPath(new URL(specifier, pathToFileURL(parentPath)))
            const resolved = resolveSourceFile(base)
            if (resolved) return { url: `${resolved}${freshQuery}`, shortCircuit: true }
          }
        }
        if (specifier.startsWith("$lib/")) {
          const resolved = resolveSourceFile(`${libraryRoot}${specifier.slice(5)}`)
          if (resolved) {
            const fresh =
              specifier === "$lib/server/load/site-info" ||
              specifier === "$lib/server/load/action-error"
            return {
              url: fresh ? `${resolved}${freshQuery}` : resolved,
              shortCircuit: true
            }
          }
        }
        return nextResolve(specifier, context)
      }
    })
  }

  const testGlobal = globalThis as typeof globalThis & {
    __cacheViewsAdminCoverage?: { superValidate: typeof superValidateForm }
  }
  let client: typeof import("../src/lib/server/deepwell/index.ts").client
  let originalClientRequest: typeof client.request
  let createRedisCacheStore: typeof import("../src/lib/server/cache/redis-store.ts").createRedisCacheStore
  let RedisFenceInvalidationSubscriber: typeof import("../src/lib/server/cache/redis-subscriber.ts").RedisFenceInvalidationSubscriber
  let articleResponse: typeof import("../src/lib/server/cache/article-response/index.ts")
  let views: typeof import("../src/lib/server/deepwell/views.ts")
  let categoryActions: Record<string, AdminAction>
  let moderationActions: Record<string, AdminAction>
  let importPost: RouteHandler
  let exportGet: RouteHandler
  let savedRedisUrl: string | undefined

  before(async () => {
    registerFreshHooks()
    testGlobal.__cacheViewsAdminCoverage = { superValidate: superValidateForm }
    ;({ client } = await import("../src/lib/server/deepwell/index.ts"))
    originalClientRequest = client.request.bind(client)
    ;({ createRedisCacheStore } = await import("../src/lib/server/cache/redis-store.ts"))
    ;({ RedisFenceInvalidationSubscriber } =
      await import("../src/lib/server/cache/redis-subscriber.ts"))
    articleResponse = await import("../src/lib/server/cache/article-response/index.ts")
    views = await import("../src/lib/server/deepwell/views.ts")
    categoryActions = (await import(
      new URL(
        "../src/lib/server/load/admin/category-settings.ts?ds52Fresh=1",
        import.meta.url
      ).href
    )) as unknown as Record<string, AdminAction>
    moderationActions = (await import(
      new URL(
        "../src/lib/server/load/admin/filters-and-moderation.ts?ds52Fresh=1",
        import.meta.url
      ).href
    )) as unknown as Record<string, AdminAction>
    ;({ POST: importPost } = (await import(
      new URL(
        "../src/routes/(native)/[x+2d]/admin/site-settings-import/+server.ts?ds52Fresh=1",
        import.meta.url
      ).href
    )) as unknown as { POST: RouteHandler })
    ;({ GET: exportGet } = (await import(
      new URL(
        "../src/routes/(native)/[x+2d]/admin/site-settings-export/+server.ts?ds52Fresh=1",
        import.meta.url
      ).href
    )) as unknown as { GET: RouteHandler })
  })

  after(() => {
    if (client && originalClientRequest) client.request = originalClientRequest
    overrideHooks?.deregister()
    moduleHooks?.deregister()
    delete testGlobal.__cacheViewsAdminCoverage
  })

  beforeEach(() => {
    savedRedisUrl = process.env.REDIS_URL
  })

  afterEach(() => {
    if (savedRedisUrl === undefined) delete process.env.REDIS_URL
    else process.env.REDIS_URL = savedRedisUrl
    client.request = originalClientRequest
  })

  const setClientHandler = (calls: RpcCall[], handler: ClientHandler) => {
    client.request = async (method, params, context) => {
      calls.push({ method, params, context: context as unknown })
      return handler(method, params as never, context as never)
    }
  }

  describe("redis cache store", () => {
    it("validates URLs, builds auth commands, and exposes state getters", () => {
      delete process.env.REDIS_URL
      assert.equal(createRedisCacheStore(), null)
      process.env.REDIS_URL = "redis://localhost"
      const fromEnv = createRedisCacheStore()
      assert.ok(fromEnv)
      assert.equal(fromEnv.redisUrl, "redis://localhost")
      assert.equal(createRedisCacheStore(""), null)
      assert.equal(createRedisCacheStore("not a url"), null)
      assert.equal(createRedisCacheStore("http://localhost"), null)
      assert.ok(createRedisCacheStore("rediss://localhost"))

      const plain = createRedisCacheStore("redis://localhost")!
      assert.deepEqual(plain.authCommands, [])
      assert.equal(plain.socket, plain.commandState.socket)
      assert.equal(plain.pending, plain.commandState.pending)
      assert.deepEqual(createRedisCacheStore("redis://localhost/")!.authCommands, [])

      assert.deepEqual(createRedisCacheStore("redis://:pass@localhost")!.authCommands, [
        ["AUTH", "pass"]
      ])
      assert.deepEqual(
        createRedisCacheStore("redis://user:p%40ss@localhost/3")!.authCommands,
        [
          ["AUTH", "user", "p@ss"],
          ["SELECT", "3"]
        ]
      )
      assert.deepEqual(createRedisCacheStore("redis://localhost/0")!.authCommands, [
        ["SELECT", "0"]
      ])
    })

    it("runs commands through a socket and validates mget/set arguments", async () => {
      const store = createRedisCacheStore("redis://localhost")!
      const commands: string[] = []
      const socket = createFakeSocket((command, fake) => {
        commands.push(command)
        if (command.includes("MGET")) {
          store.handleData(Buffer.from("*2\r\n$1\r\na\r\n$1\r\nb\r\n"))
        } else if (command.includes("PTTL")) {
          store.handleData(Buffer.from(":123\r\n"))
        } else if (command.includes("GET")) {
          const value = command.includes("cache-key")
            ? "$5\r\nvalue\r\n"
            : "$4\r\nmiss\r\n"
          if (!fake.destroyed) store.handleData(Buffer.from(value))
        } else {
          store.handleData(Buffer.from("+OK\r\n"))
        }
      })
      store.commandState.socket = socket as never

      assert.equal(await store.get("cache-key"), "value")
      assert.equal(await store.pttl("cache-key"), 123)
      assert.deepEqual(await store.mget(["a", "b"]), ["a", "b"])
      assert.deepEqual(await store.mget([]), [])
      assert.deepEqual(await store.mget(null as never), [])
      assert.equal(await store.set("set-key", "set-value", 30), true)
      assert.equal(await store.set("set-key", "set-value", 0), true)
      assert.equal(await store.set("set-key", "set-value", 1.5), true)
      assert.equal(await store.set("set-key", "set-value", -1), true)
      assert.equal(await store.set("set-key", "set-value"), true)
      const setex = commands.find((command) => command.includes("SETEX"))
      assert.ok(setex?.includes("30"))
      assert.equal(commands.filter((command) => command.includes("SETEX")).length, 1)
      assert.equal(
        commands.filter((command) => command.includes("\r\nSET\r\n")).length,
        4
      )

      let mgetNonArray = true
      store.command = async (parts) => {
        if (parts[0] === "MGET") return mgetNonArray ? "+OK\r\n" : ["x"]
        return null
      }
      assert.deepEqual(await store.mget(["x"]), [])
      mgetNonArray = false
      assert.deepEqual(await store.mget(["x"]), ["x"])
    })

    it("handles fragmented responses and rejects malformed payloads with both error shapes", async () => {
      const store = createRedisCacheStore("redis://localhost")!
      const socket = createFakeSocket(() => {})
      store.commandState.socket = socket as never

      const pending = store.writeCommand(["GET", "fragmented"])
      store.handleData(Buffer.from("$5\r\nab"))
      store.handleData(Buffer.from("cde\r\n"))
      assert.equal(await pending, "abcde")

      const errorPending = store.writeCommand(["GET", "error"])
      store.handleData(Buffer.from("?bad\r\n"))
      await assert.rejects(errorPending, /unsupported Redis response type/)

      socket.destroyed = false
      store.commandState.socket = socket as never
      const plainErrorPending = store.writeCommand(["GET", "plain-error"])
      const plainFailure = { toString: () => "plain failure" }
      store.commandState.decoder = {
        append() {},
        read() {
          throw plainFailure
        }
      } as never
      store.handleData(Buffer.from("ignored"))
      await assert.rejects(plainErrorPending, { message: "plain failure" })

      socket.destroyed = false
      store.commandState.socket = socket as never
      store.commandState.decoder = {
        append() {},
        read() {
          throw new Error("empty pending failure")
        }
      } as never
      store.commandState.pending = {
        length: 1,
        shift: () => undefined
      } as never
      store.handleData(Buffer.from("ignored"))
      assert.equal(store.commandState.pending.length, 0)
    })

    it("connects once for concurrent callers and reuses an open socket", async () => {
      const server = await listen()
      const store = createRedisCacheStore(`redis://127.0.0.1:${server.port}`)!
      try {
        const first = store.connect()
        const second = store.connect()
        await Promise.all([first, second])
        assert.ok(store.socket)
        await store.connect()
        assert.equal(store.socket?.destroyed, false)
        store.socket?.emit("close")
        assert.equal(store.socket, null)
      } finally {
        store.reset()
        await server.close()
      }
    })

    it("connects with auth commands attached to a real socket", async () => {
      const server = await listen((socket) => {
        socket.on("data", () => {
          socket.write("+OK\r\n")
        })
      })
      const store = createRedisCacheStore(`redis://user:pass@127.0.0.1:${server.port}/2`)!
      try {
        await store.connect()
        assert.ok(store.socket && !store.socket.destroyed)
      } finally {
        store.reset()
        await server.close()
      }
    })

    it("resets on auth timeout and subscriber command timeout", async () => {
      const silence = await listen()
      const store = createRedisCacheStore(`redis://:pw@127.0.0.1:${silence.port}`)!
      const subscriber = new RedisFenceInvalidationSubscriber(
        `redis://127.0.0.1:${silence.port}`,
        []
      )
      let disconnects = 0
      subscriber.subscribe({
        channel: "timeout-channel",
        onDisconnect: () => {
          disconnects += 1
        }
      })
      try {
        const storeResult = store.connect().then(
          () => "resolved",
          (error: unknown) => (error as Error).message
        )
        await waitFor(
          () => disconnects > 0 && !subscriber.running,
          "subscriber command did not time out"
        )
        assert.equal(await storeResult, "Redis command timed out")
        assert.equal(subscriber.subscribed, false)
      } finally {
        subscriber.close()
        store.reset()
        await silence.close()
      }
    })

    it("passes subscriptions to the fence invalidation subscriber", async () => {
      const store = createRedisCacheStore("redis://127.0.0.1:1")!
      const subscriber = store.subscribe({ channel: "store-channel" })
      assert.ok(subscriber instanceof RedisFenceInvalidationSubscriber)
      subscriber.close()
      await new Promise((resolve) => setImmediate(resolve))
    })
  })

  describe("redis fence invalidation subscriber", () => {
    it("subscribes with optional callbacks omitted and ignores repeated subscribe", async () => {
      const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      const writes: string[] = []
      subscriber.commandState.socket = createFakeSocket((command) => {
        writes.push(command)
        if (command.includes("SUBSCRIBE")) {
          subscriber.handleData(Buffer.from(redisArray("subscribe", "chan")))
        }
      }) as never
      subscriber.subscribe({ channel: "chan" })
      await waitFor(
        () => subscriber.subscribed && !subscriber.running,
        "subscriber did not finish subscribing"
      )
      assert.equal(subscriber.onSubscribed, null)
      assert.equal(subscriber.onMessage, null)
      assert.equal(subscriber.onDisconnect, null)
      assert.equal(subscriber.onMalformed, null)
      assert.equal(writes.length, 1)
      subscriber.subscribe({ channel: "other" })
      assert.equal(subscriber.channel, "chan")
      subscriber.close()
    })

    it("returns early from run when running or stopped", async () => {
      const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      subscriber.running = true
      await subscriber.run()
      assert.equal(subscriber.running, true)
      subscriber.running = false
      subscriber.stopped = true
      await subscriber.run()
      assert.equal(subscriber.running, false)
    })

    it("invokes all callbacks and authenticates before subscribing", async () => {
      const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [
        ["AUTH", "pw"],
        ["SELECT", 2]
      ])
      const writes: string[] = []
      let subscribed = 0
      subscriber.commandState.socket = createFakeSocket((command) => {
        writes.push(command)
        if (command.includes("AUTH") || command.includes("SELECT")) {
          subscriber.handleData(Buffer.from("+OK\r\n"))
        } else if (command.includes("SUBSCRIBE")) {
          subscriber.handleData(Buffer.from(redisArray("subscribe", "chan")))
        }
      }) as never
      subscriber.subscribe({
        channel: "chan",
        onSubscribed: () => {
          subscribed += 1
        },
        onMessage: () => {},
        onDisconnect: () => {},
        onMalformed: () => {}
      })
      await waitFor(
        () => subscriber.subscribed && !subscriber.running,
        "subscriber did not authenticate and subscribe"
      )
      assert.equal(subscribed, 1)
      assert.equal(writes.length, 3)
      subscriber.close()
    })

    it("reports malformed subscribe responses and catches synchronous errors", async () => {
      const responses = [
        "+OK\r\n",
        redisArray("other", "chan"),
        redisArray("subscribe", "wrong")
      ]
      for (const response of responses) {
        const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
        let malformed = 0
        let disconnected = 0
        subscriber.commandState.socket = createFakeSocket((command) => {
          if (command.includes("SUBSCRIBE")) {
            subscriber.handleData(Buffer.from(response))
          }
        }) as never
        subscriber.subscribe({
          channel: "chan",
          onMalformed: () => {
            malformed += 1
          },
          onDisconnect: () => {
            disconnected += 1
          }
        })
        await waitFor(
          () => malformed > 0 && !subscriber.running,
          "malformed subscribe response was not reported"
        )
        assert.equal(subscriber.subscribed, false)
        assert.equal(disconnected, 1)
        subscriber.close()
      }

      const silentlyMalformed = new RedisFenceInvalidationSubscriber(
        "redis://127.0.0.1:1",
        []
      )
      silentlyMalformed.commandState.socket = createFakeSocket((command) => {
        if (command.includes("SUBSCRIBE")) {
          silentlyMalformed.handleData(Buffer.from("+OK\r\n"))
        }
      }) as never
      silentlyMalformed.subscribe({ channel: "chan" })
      await waitFor(
        () => !silentlyMalformed.running && silentlyMalformed.retryTimer !== null,
        "silently malformed subscriber did not reset"
      )
      silentlyMalformed.close()

      const throwing = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      let thrownDisconnected = 0
      throwing.commandState.socket = createFakeSocket(() => {
        throw new Error("write failed")
      }) as never
      throwing.subscribe({
        channel: "chan",
        onDisconnect: () => {
          thrownDisconnected += 1
        }
      })
      await waitFor(
        () => thrownDisconnected > 0 && !throwing.running,
        "throwing subscriber did not reset"
      )
      throwing.close()
    })

    it("retries when the channel is missing and clears retry timers on close", async () => {
      const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      let disconnects = 0
      subscriber.commandState.socket = createFakeSocket(() => {}) as never
      subscriber.subscribe({
        channel: "",
        onDisconnect: () => {
          disconnects += 1
        }
      })
      await waitFor(() => disconnects >= 2, "missing channel did not retry")
      assert.equal(subscriber.subscribed, false)
      subscriber.close()
      assert.equal(subscriber.retryTimer, null)

      const fresh = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      fresh.scheduleRetry()
      fresh.started = true
      fresh.subscribed = true
      fresh.scheduleRetry()
      fresh.close()
      fresh.reset()
      fresh.scheduleRetry()
    })

    it("delivers pubsub messages, reports malformed frames, and resolves pending commands", () => {
      const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      subscriber.channel = "chan"
      const messages: string[] = []
      let malformed = 0
      subscriber.onMessage = (message) => messages.push(message)
      subscriber.onMalformed = () => {
        malformed += 1
      }
      subscriber.handleData(Buffer.from(redisArray("message", "chan", "payload")))
      assert.deepEqual(messages, ["payload"])

      subscriber.handleData(Buffer.from("+scalar\r\n"))
      subscriber.handleData(Buffer.from(redisArray("other", "chan", "payload")))
      subscriber.handleData(Buffer.from(redisArray("message", "other", "payload")))
      subscriber.handleData(Buffer.from("*3\r\n+message\r\n+chan\r\n:5\r\n"))
      assert.equal(malformed, 4)

      subscriber.handleData(Buffer.from("$5\r\nab"))
      assert.equal(malformed, 4)

      const optionalCallbacks = new RedisFenceInvalidationSubscriber(
        "redis://127.0.0.1:1",
        []
      )
      optionalCallbacks.channel = "chan"
      optionalCallbacks.handleData(Buffer.from(redisArray("message", "chan", "ignored")))
      optionalCallbacks.handleData(Buffer.from("+scalar\r\n"))
      assert.equal(optionalCallbacks.subscribed, false)
      optionalCallbacks.started = true
      optionalCallbacks.close()

      const pendingSubscriber = new RedisFenceInvalidationSubscriber(
        "redis://127.0.0.1:1",
        []
      )
      pendingSubscriber.channel = "chan"
      let resolved: unknown
      pendingSubscriber.commandState.pending.push({
        resolve: (value) => {
          resolved = value
        },
        reject: () => {}
      })
      pendingSubscriber.handleData(Buffer.from("+OK\r\n"))
      assert.equal(resolved, "OK")
    })

    it("rejects pending commands on parser errors and handles missing pending queues", () => {
      const subscriber = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      subscriber.started = true
      let rejection: Error | undefined
      let malformed = 0
      let disconnected = 0
      subscriber.onMalformed = () => {
        malformed += 1
      }
      subscriber.onDisconnect = () => {
        disconnected += 1
      }
      subscriber.commandState.pending.push({
        resolve: () => {},
        reject: (error) => {
          rejection = error
        }
      })
      subscriber.handleData(Buffer.from("$nope\r\n"))
      assert.match(rejection?.message ?? "", /invalid Redis bulk string length/u)
      assert.equal(malformed, 1)
      assert.equal(disconnected, 1)
      subscriber.close()

      const plainError = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      let plainRejection: Error | undefined
      plainError.commandState.pending.push({
        resolve: () => {},
        reject: (error) => {
          plainRejection = error
        }
      })
      const rawDecoderError = { toString: () => "raw decoder error" }
      plainError.commandState.decoder = {
        append() {},
        read() {
          throw rawDecoderError
        }
      } as never
      plainError.handleData(Buffer.from("ignored"))
      assert.equal(plainRejection?.message, "raw decoder error")

      const emptyPending = new RedisFenceInvalidationSubscriber("redis://127.0.0.1:1", [])
      let emptyMalformed = 0
      emptyPending.onMalformed = () => {
        emptyMalformed += 1
      }
      emptyPending.handleData(Buffer.from("$nope\r\n"))
      assert.equal(emptyMalformed, 1)
    })

    it("connects to a real pubsub server through the cache store subscription", async () => {
      const channel = "test:subscriber"
      const server = await listen((socket) => {
        socket.on("data", (chunk) => {
          const text = chunk.toString("utf8")
          if (text.includes("SUBSCRIBE")) {
            socket.write(redisArray("subscribe", channel))
          } else {
            socket.write("+OK\r\n")
          }
        })
      })
      const store = createRedisCacheStore(`redis://127.0.0.1:${server.port}`)!
      let subscribed = 0
      const subscriber = store.subscribe({
        channel,
        onSubscribed: () => {
          subscribed += 1
        },
        onMessage: () => {},
        onDisconnect: () => {},
        onMalformed: () => {}
      })
      try {
        await waitFor(() => subscribed === 1, "real subscriber did not subscribe")
        assert.equal(subscriber.subscribed, true)
        subscriber.handleData(Buffer.from(redisArray("message", channel, "real")))
        subscriber.commandState.socket?.emit("close")
        assert.equal(subscriber.subscribed, false)
      } finally {
        subscriber.close()
        store.reset()
        await server.close()
      }
    })
  })

  describe("article response index", () => {
    const baseInput = {
      siteId: 9,
      siteSlug: "scp-wiki",
      requestHost: "scp-wiki.wikijump.test",
      requestLocales: ["en"],
      backendLocales: ["en"]
    }
    const validRouteId = "/(app)/[slug]/[...extra]"

    const metadataFor = (
      overrides: Partial<
        Parameters<typeof articleResponse.buildAnonymousArticleResponseCacheMetadata>[0]
      > = {}
    ) => {
      const metadata = articleResponse.buildAnonymousArticleResponseCacheMetadata({
        ...baseInput,
        deepwellArticlePageCacheKey: "deepwell-key",
        ...overrides
      })
      assert.ok(metadata)
      return metadata
    }

    const tokenMetadataFor = (
      overrides: Partial<
        Parameters<typeof articleResponse.buildAnonymousArticleResponseTokenKey>[0]
      > = {}
    ) => ({
      ...baseInput,
      route: null,
      publicContentFence: "5",
      permissionFence: "anonymous-page-view-v1",
      ...overrides
    })

    it("evaluates cache eligibility across every rejection branch", () => {
      const url = new URL("https://scp-wiki.wikijump.test/scp-173")
      const base = {
        method: "GET",
        routeId: validRouteId,
        url,
        siteId: 9,
        siteSlug: "scp-wiki",
        cookieHeader: null
      }
      assert.deepEqual(articleResponse.canConsiderAnonymousArticleResponseCache(base), {
        cacheable: true
      })

      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          method: "POST"
        }),
        { cacheable: false, reason: "method" }
      )
      const dataUrl = new URL("https://scp-wiki.wikijump.test/scp-173/__data.json")
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          url: dataUrl
        }),
        { cacheable: false, reason: "data-request" }
      )
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          requestUrl: dataUrl
        }),
        { cacheable: false, reason: "data-request" }
      )
      for (const routeId of [null, undefined, "/(app)/other"]) {
        assert.deepEqual(
          articleResponse.canConsiderAnonymousArticleResponseCache({ ...base, routeId }),
          { cacheable: false, reason: "route" }
        )
      }
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          url: new URL("https://scp-wiki.wikijump.test/scp-173?x=1")
        }),
        { cacheable: false, reason: "query" }
      )
      for (const siteId of [1.5, 0, -1]) {
        assert.deepEqual(
          articleResponse.canConsiderAnonymousArticleResponseCache({ ...base, siteId }),
          { cacheable: false, reason: "site-id" }
        )
      }
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          siteSlug: ""
        }),
        { cacheable: false, reason: "site-slug" }
      )
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          cookieHeader: "other=1; wikijump_token=secret"
        }),
        { cacheable: false, reason: "session-cookie" }
      )
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          cookieHeader: "wikijump_token"
        }),
        { cacheable: false, reason: "session-cookie" }
      )
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          cookieHeader: "other=1"
        }),
        { cacheable: true }
      )
      const routeCases: ({ slug?: string; extra?: string } | null | undefined)[] = [
        undefined,
        null,
        {},
        { extra: undefined },
        { extra: null as never },
        { extra: "" }
      ]
      for (const route of routeCases) {
        assert.deepEqual(
          articleResponse.canConsiderAnonymousArticleResponseCache({ ...base, route }),
          { cacheable: true },
          JSON.stringify(route)
        )
      }
      assert.deepEqual(
        articleResponse.canConsiderAnonymousArticleResponseCache({
          ...base,
          route: { slug: "scp-173", extra: "history" }
        }),
        { cacheable: false, reason: "extra" }
      )
    })

    it("builds metadata and cache/token keys with defaults and invalid inputs", () => {
      assert.equal(
        articleResponse.buildAnonymousArticleResponseCacheMetadata({
          ...baseInput,
          siteId: 0,
          deepwellArticlePageCacheKey: "key"
        }),
        null
      )
      for (const deepwellArticlePageCacheKey of [null, undefined, ""]) {
        assert.equal(
          articleResponse.buildAnonymousArticleResponseCacheMetadata({
            ...baseInput,
            deepwellArticlePageCacheKey
          }),
          null
        )
      }
      assert.equal(
        articleResponse.buildAnonymousArticleResponseCacheMetadata({
          ...baseInput,
          deepwellArticlePageCacheKey: "key",
          publicContentFence: ""
        }),
        null
      )
      assert.equal(
        articleResponse.buildAnonymousArticleResponseCacheMetadata({
          ...baseInput,
          deepwellArticlePageCacheKey: "key",
          permissionFence: ""
        }),
        null
      )

      const metadata = metadataFor()
      assert.equal(metadata.publicContentFence, "0")
      assert.equal(metadata.permissionFence, "anonymous-page-view-v1")
      const customMetadata = metadataFor({
        publicContentFence: "12",
        permissionFence: "custom"
      })
      const cacheKey =
        articleResponse.buildAnonymousArticleResponseCacheKey(customMetadata)
      assert.match(cacheKey, /^framerail:article-response:v1:site=9:/u)
      assert.ok(cacheKey.includes("content=12"))
      assert.ok(cacheKey.includes("permission=custom"))

      const tokenKey =
        articleResponse.buildAnonymousArticleResponseTokenKey(tokenMetadataFor())
      assert.match(tokenKey, /^framerail:article-response-token:v1:site=9:/u)
      assert.ok(
        tokenKey.includes(
          `permission=${Buffer.from("anonymous-page-view-v1").toString("hex")}`
        )
      )

      const routedKeys = [
        articleResponse.buildAnonymousArticleResponseTokenKey(
          tokenMetadataFor({ route: null })
        ),
        articleResponse.buildAnonymousArticleResponseTokenKey(
          tokenMetadataFor({ route: undefined })
        ),
        articleResponse.buildAnonymousArticleResponseTokenKey(
          tokenMetadataFor({ route: { slug: "s", extra: "e" } })
        ),
        articleResponse.buildAnonymousArticleResponseTokenKey(
          tokenMetadataFor({ route: {} })
        ),
        articleResponse.buildAnonymousArticleResponseTokenKey(
          tokenMetadataFor({ route: { slug: "s" } })
        )
      ]
      assert.equal(new Set(routedKeys).size, 3)
    })

    it("reads cached responses and entries while honoring null metadata", async () => {
      const store = articleResponse.createMemoryArticleResponseCacheStore()
      const metadata = metadataFor({ publicContentFence: "7", permissionFence: "perm" })
      const key = articleResponse.buildAnonymousArticleResponseCacheKey(metadata)
      await store.set(
        key,
        JSON.stringify({
          status: 200,
          headers: [["content-type", "text/plain"]],
          body: "cached body"
        }),
        60
      )

      assert.equal(
        await articleResponse.readAnonymousArticleResponseCache({
          store: null,
          metadata: null
        }),
        null
      )
      assert.equal(
        await articleResponse.readAnonymousArticleResponseCacheEntry({
          store: null,
          metadata: null
        }),
        null
      )
      assert.equal(
        await articleResponse.readAnonymousArticleResponseCacheEntryWithSerialized({
          store: null,
          metadata: null
        }),
        null
      )

      const response = await articleResponse.readAnonymousArticleResponseCache({
        store,
        metadata
      })
      assert.ok(response)
      assert.equal(response.status, 200)
      assert.equal(await response.text(), "cached body")

      const entry = await articleResponse.readAnonymousArticleResponseCacheEntry({
        store,
        metadata
      })
      assert.deepEqual(entry, {
        status: 200,
        headers: [["content-type", "text/plain"]],
        body: "cached body"
      })

      const withSerialized =
        await articleResponse.readAnonymousArticleResponseCacheEntryWithSerialized({
          store,
          metadata
        })
      assert.ok(withSerialized)
      assert.equal(withSerialized.entry.body, "cached body")
      assert.equal(JSON.parse(withSerialized.serialized).body, "cached body")
    })

    it("reads token lookups, values, and keys across all outcomes", async () => {
      const tokenMetadata = tokenMetadataFor()
      const key = articleResponse.buildAnonymousArticleResponseTokenKey(tokenMetadata)

      const storeWith = (value: unknown) => ({
        async get() {
          return value
        },
        async set() {
          return true
        }
      })
      const throwingStore = {
        async get(): Promise<unknown> {
          throw new Error("store failed")
        },
        async set() {
          return true
        }
      }

      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenLookup({
          store: storeWith(null),
          tokenMetadata: null
        }),
        { status: "error" }
      )
      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenLookup({
          store: null,
          tokenMetadata
        }),
        { status: "error" }
      )
      for (const cached of [null, undefined]) {
        assert.deepEqual(
          await articleResponse.readAnonymousArticleResponseTokenLookup({
            store: storeWith(cached),
            tokenMetadata
          }),
          { status: "miss" }
        )
      }
      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenLookup({
          store: storeWith(42),
          tokenMetadata
        }),
        { status: "error" }
      )
      for (const cached of [
        "not-json",
        JSON.stringify(null),
        JSON.stringify("text"),
        JSON.stringify({}),
        JSON.stringify({ articlePageCacheKey: "" }),
        JSON.stringify({ articlePageCacheKey: "key", writtenAt: "bad" }),
        '{"articlePageCacheKey":"key","writtenAt":1e999}'
      ]) {
        assert.deepEqual(
          await articleResponse.readAnonymousArticleResponseTokenLookup({
            store: storeWith(cached),
            tokenMetadata
          }),
          { status: "error" },
          cached
        )
      }
      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenLookup({
          store: throwingStore,
          tokenMetadata
        }),
        { status: "error" }
      )

      const withoutWrittenAt = JSON.stringify({ articlePageCacheKey: "deepwell-key" })
      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenLookup({
          store: storeWith(withoutWrittenAt),
          tokenMetadata
        }),
        { status: "hit", value: { articlePageCacheKey: "deepwell-key" } }
      )
      const withWrittenAt = JSON.stringify({
        articlePageCacheKey: "deepwell-key",
        writtenAt: 1234
      })
      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenLookup({
          store: storeWith(withWrittenAt),
          tokenMetadata
        }),
        { status: "hit", value: { articlePageCacheKey: "deepwell-key", writtenAt: 1234 } }
      )
      assert.deepEqual(
        await articleResponse.readAnonymousArticleResponseTokenValue({
          store: storeWith(withWrittenAt),
          tokenMetadata
        }),
        { articlePageCacheKey: "deepwell-key", writtenAt: 1234 }
      )
      assert.equal(
        await articleResponse.readAnonymousArticleResponseTokenValue({
          store: storeWith(null),
          tokenMetadata
        }),
        null
      )
      assert.equal(
        await articleResponse.readAnonymousArticleResponseToken({
          store: storeWith(withWrittenAt),
          tokenMetadata
        }),
        "deepwell-key"
      )
      assert.equal(
        await articleResponse.readAnonymousArticleResponseToken({
          store: storeWith(null),
          tokenMetadata
        }),
        null
      )
      assert.equal(key.includes("content=5"), true)
    })

    it("writes tokens after fence checks and rejects invalid or failing stores", async () => {
      const tokenMetadata = tokenMetadataFor()
      const memory = articleResponse.createMemoryArticleResponseCacheStore()
      await memory.set(
        articleResponse.buildPublicContentFenceKey(baseInput.siteId),
        "5",
        60
      )
      const permissionKeys = articleResponse.buildAnonymousPermissionFenceKeys(
        baseInput.siteId
      )
      await memory.set(permissionKeys.siteKey, "7", 60)
      await memory.set(permissionKeys.userKey, "8", 60)
      const matchedMetadata = tokenMetadataFor({ permissionFence: "site=7,user=8" })

      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: null,
          tokenMetadata: null,
          deepwellArticlePageCacheKey: "key"
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: memory,
          tokenMetadata,
          deepwellArticlePageCacheKey: ""
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: null,
          tokenMetadata,
          deepwellArticlePageCacheKey: "key"
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: memory,
          tokenMetadata: { ...tokenMetadata, publicContentFence: "99" },
          deepwellArticlePageCacheKey: "key"
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: memory,
          tokenMetadata: {
            ...matchedMetadata,
            publicContentFence: "5",
            permissionFence: "site=7,user=9"
          },
          deepwellArticlePageCacheKey: "key"
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: memory,
          tokenMetadata: matchedMetadata,
          deepwellArticlePageCacheKey: "deepwell-key"
        }),
        true
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: memory,
          tokenMetadata: matchedMetadata,
          deepwellArticlePageCacheKey: "explicit-ttl",
          ttlSeconds: 90
        }),
        true
      )

      const fences = new Map<string, unknown>([
        [articleResponse.buildPublicContentFenceKey(baseInput.siteId), "5"],
        [permissionKeys.siteKey, "7"],
        [permissionKeys.userKey, "8"]
      ])
      const fakeStore = {
        async get(key: string) {
          return fences.get(key) ?? null
        },
        async set() {
          return false
        }
      }
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: fakeStore,
          tokenMetadata: matchedMetadata,
          deepwellArticlePageCacheKey: "key"
        }),
        false
      )
      const throwingStore = {
        async get(key: string) {
          return fences.get(key) ?? null
        },
        async set(): Promise<unknown> {
          throw new Error("set failed")
        }
      }
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseToken({
          store: throwingStore,
          tokenMetadata: matchedMetadata,
          deepwellArticlePageCacheKey: "key"
        }),
        false
      )
    })

    it("writes cached responses only for 200 responses without set-cookie", async () => {
      const metadata = metadataFor()
      const store = articleResponse.createMemoryArticleResponseCacheStore()

      assert.equal(
        await articleResponse.writeAnonymousArticleResponseCache({
          store,
          metadata: null,
          response: new Response("x")
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseCache({
          store,
          metadata,
          response: new Response("missing", { status: 404 })
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseCache({
          store,
          metadata,
          response: new Response("x", {
            status: 200,
            headers: { "set-cookie": "a=b" }
          })
        }),
        false
      )
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseCache({
          store,
          metadata,
          response: new Response("cached", {
            status: 200,
            headers: { "content-type": "text/html" }
          }),
          ttlSeconds: 120
        }),
        true
      )
      const stored = await articleResponse.readAnonymousArticleResponseCache({
        store,
        metadata
      })
      assert.ok(stored)
      assert.equal(await stored.text(), "cached")

      const failingStore = {
        async get() {
          return null
        },
        async set() {
          return false
        }
      }
      assert.equal(
        await articleResponse.writeAnonymousArticleResponseCache({
          store: failingStore,
          metadata,
          response: new Response("nope")
        }),
        false
      )

      assert.equal(
        typeof articleResponse.configureArticleResponseRefreshSecret,
        "function"
      )
      assert.equal(
        typeof articleResponse.createMemoryArticleResponseFenceCache,
        "function"
      )
      assert.equal(typeof articleResponse.createLocalArticleResponseHotCache, "function")
      assert.equal(typeof articleResponse.normalizeCachedArticleResponseEntry, "function")
      assert.equal(typeof articleResponse.deserializeCachedArticleResponse, "function")
      assert.equal(
        typeof articleResponse.readAnonymousArticleResponseCacheFences,
        "function"
      )
      assert.equal(typeof articleResponse.ARTICLE_RESPONSE_CACHE_TTL_SECONDS, "number")
    })
  })

  describe("deepwell view client functions", () => {
    const invalidSession = () =>
      Object.assign(new Error("session invalid"), { code: DEEPWELL_SESSION_INVALID })

    it("sends preload, article view, cache metadata, and admin view RPCs", async () => {
      const calls: RpcCall[] = []
      setClientHandler(calls, (method) => ({ method }))

      const viewer = await views.preloadView(9, ["en"], "token")
      assert.deepEqual(viewer, { method: "preload_view" })
      assert.deepEqual(calls[0], {
        method: "preload_view",
        params: { site_id: 9, locales: ["en"], session_token: "token" },
        context: undefined
      })

      const page = await views.pageView(
        9,
        ["ja"],
        { slug: "page", extra: "source" },
        "token"
      )
      assert.deepEqual(page, { method: "page_view" })
      assert.deepEqual(calls[1].params, {
        site_id: 9,
        locales: ["ja"],
        session_token: "token",
        route: { slug: "page", extra: "source" }
      })

      const article = await views.articleView(9, ["en"], null, "token")
      assert.deepEqual(article, { method: "article_view" })
      assert.deepEqual(calls[2].params, {
        site_id: 9,
        locales: ["en"],
        session_token: "token",
        route: null
      })

      const metadata = await views.articleViewCacheMetadata(9, ["en"], null)
      assert.deepEqual(metadata, { method: "article_view_cache_metadata" })
      assert.deepEqual(calls[3].params, {
        site_id: 9,
        locales: ["en"],
        session_token: null,
        route: null
      })

      const admin = await views.adminView(9, ["en"], "token")
      assert.deepEqual(admin, { method: "admin_view" })
      assert.deepEqual(calls[4].params, {
        site_id: 9,
        locales: ["en"],
        session_token: "token"
      })
      const anonymousPreload = await views.preloadView(9, ["en"], undefined)
      assert.deepEqual(anonymousPreload, { method: "preload_view" })
    })

    it("retries anonymous fallback only for invalid session tokens", async () => {
      const calls: RpcCall[] = []
      let attempt = 0
      setClientHandler(calls, (method) => {
        if (method === "page_view") {
          attempt += 1
          if (attempt === 1) throw invalidSession()
          return { type: "found" }
        }
        if (method === "admin_view") {
          if (calls.filter((call) => call.method === "admin_view").length === 1) {
            throw invalidSession()
          }
          return { type: "site_found" }
        }
        return null
      })

      assert.deepEqual(await views.pageView(9, ["en"], null, "stale"), { type: "found" })
      assert.equal(calls[0].params.session_token, "stale")
      assert.equal(calls[1].params.session_token, undefined)

      assert.deepEqual(await views.adminView(9, ["en"], "stale"), { type: "site_found" })
      assert.equal(calls[2].params.session_token, "stale")
      assert.equal(calls[3].params.session_token, undefined)

      calls.length = 0
      setClientHandler(calls, () => {
        throw invalidSession()
      })
      await assert.rejects(views.pageView(9, ["en"], null, undefined), /session invalid/)
      assert.equal(calls.length, 1)

      calls.length = 0
      setClientHandler(calls, () => {
        throw new Error("other failure")
      })
      await assert.rejects(views.pageView(9, ["en"], null, "token"), /other failure/)
      assert.equal(calls.length, 1)
      await assert.rejects(views.adminView(9, ["en"], undefined), /other failure/)
    })
  })

  describe("filter and moderation admin actions", () => {
    const validFilterFields = {
      regex: "  spam  ",
      description: "  desc  ",
      filterTypes: ["User", "Email", "Page", "File", "Forum", "Message"],
      caseSensitive: true,
      matchKind: "regex",
      severity: "block",
      publicReason: ""
    }

    const setModerationClient = (calls: RpcCall[], failMethod?: string) => {
      setClientHandler(calls, (method) => {
        if (failMethod === method) {
          throw Object.assign(new Error("rate limited"), { code: DEEPWELL_RATE_LIMITED })
        }
        if (method === "filter_create") return { filter_id: 5 }
        if (method === "filter_update") return { filter_id: 5 }
        if (method === "filter_delete") return { filter_id: 5 }
        if (method === "filter_restore") return { filter_id: 5 }
        if (method === "slug_rule_create") return { slug_rule_id: 8 }
        if (method === "slug_rule_delete") return { slug_rule_id: 8 }
        if (method === "moderation_review_resolve") return { review_item_id: 12 }
        return { ok: true }
      })
    }

    it("validates filter form fields, scope, tier fields, and filter IDs", async () => {
      const calls: RpcCall[] = []
      setModerationClient(calls)

      const created = await moderationActions.filterCreateAction(
        actionEvent(validFilterFields)
      )
      assert.equal(created.filterManagement, true)
      assert.equal(calls[0].method, "filter_create")
      assert.equal(calls[0].params.site_id, SITE_ID)
      assert.equal(calls[0].params.regex, "spam")
      assert.equal(calls[0].params.description, "desc")
      assert.equal(calls[0].params.case_sensitive, true)
      assert.equal(calls[0].params.public_reason, null)

      const platform = await moderationActions.filterCreateAction(
        actionEvent({
          regex: "needle",
          filterTypes: "Page",
          matchKind: "substring",
          severity: "flag",
          publicReason: "  reason  ",
          scope: "platform"
        })
      )
      assert.equal(platform.filterManagement, true)
      assert.equal(calls[1].params.site_id, null)
      assert.equal(calls[1].params.public_reason, "reason")
      assert.equal(calls[1].params.match_kind, "substring")
      assert.equal(calls[1].params.severity, "flag")
      assert.equal(calls[1].params.description, "")

      const substringBlock = await moderationActions.filterUpdateAction(
        actionEvent({
          ...validFilterFields,
          filterId: 5,
          regex: "literal",
          matchKind: "substring",
          severity: "block",
          publicReason: "reason"
        })
      )
      assert.equal(substringBlock.filterManagement, true)
      assert.equal(calls[2].params.match_kind, "substring")

      const defaultTier = await moderationActions.filterUpdateAction(
        actionEvent({
          ...validFilterFields,
          filterId: 5,
          matchKind: undefined,
          severity: undefined
        })
      )
      assert.equal(defaultTier.filterManagement, true)

      const missingFields = await moderationActions.filterCreateAction(
        actionEvent({ filterTypes: "User", severity: "block" })
      )
      assert.equal(missingFields.status, 400)
      assert.equal(missingFields.data?.message, "invalid filter regex")

      const invalidUpdate = await moderationActions.filterUpdateAction(
        actionEvent({ filterId: 5, regex: "x", filterTypes: "User", matchKind: "bad" })
      )
      assert.equal(invalidUpdate.status, 400)

      const invalidCases: [Record<string, unknown>, string][] = [
        [{ ...validFilterFields, regex: "" }, "invalid filter regex"],
        [{ ...validFilterFields, regex: "x".repeat(4097) }, "invalid filter regex"],
        [{ ...validFilterFields, filterTypes: "Bad" }, "invalid filter type"],
        [{ ...validFilterFields, matchKind: "bad" }, "invalid filter tier fields"],
        [{ ...validFilterFields, severity: "bad" }, "invalid filter tier fields"],
        [
          {
            ...validFilterFields,
            matchKind: "substring",
            severity: "block",
            publicReason: ""
          },
          "literal block filters require a public reason"
        ],
        [{ ...validFilterFields, scope: "bad" }, "invalid filter scope"]
      ]
      for (const [fields, message] of invalidCases) {
        const result = await moderationActions.filterCreateAction(actionEvent(fields))
        assert.equal(result.status, 400, message)
        assert.equal(result.data?.message, message)
      }

      for (const invalidId of ["abc", "0", "-2"]) {
        for (const [name, field] of [
          ["filterUpdateAction", "filterId"],
          ["filterDeleteAction", "filterId"],
          ["filterRestoreAction", "filterId"],
          ["slugRuleDeleteAction", "slugRuleId"]
        ] as const) {
          const result = await moderationActions[name](
            actionEvent({
              ...validFilterFields,
              [field]: invalidId
            })
          )
          assert.equal(result.status, 400, `${name} ${invalidId}`)
          assert.equal(result.data?.message, `invalid ${field}`)
        }
      }

      const updated = await moderationActions.filterUpdateAction(
        actionEvent({ ...validFilterFields, filterId: "5", severity: "flag" })
      )
      assert.equal(updated.filterManagement, true)
      const deleted = await moderationActions.filterDeleteAction(
        actionEvent({ filterId: 5 })
      )
      assert.equal(deleted.filterManagement, true)
      const restored = await moderationActions.filterRestoreAction(
        actionEvent({ filterId: 5 })
      )
      assert.equal(restored.filterManagement, true)

      for (const name of [
        "filterCreateAction",
        "filterUpdateAction",
        "filterDeleteAction",
        "filterRestoreAction",
        "slugRuleCreateAction",
        "slugRuleDeleteAction",
        "moderationReviewResolveAction"
      ]) {
        const result = await moderationActions[name](actionEvent({}, null))
        assert.equal(result.status, 401, name)
      }
    })

    it("validates slug rules and moderation review resolutions", async () => {
      const calls: RpcCall[] = []
      setModerationClient(calls)

      const defaultKind = await moderationActions.slugRuleCreateAction(
        actionEvent({ pattern: "  bad slug  " })
      )
      assert.equal(defaultKind.slugRuleManagement, true)
      assert.equal(calls[0].params.kind, "blacklist")
      assert.equal(calls[0].params.pattern, "bad slug")
      assert.equal(calls[0].params.note, null)

      const whitelist = await moderationActions.slugRuleCreateAction(
        actionEvent({ pattern: "good", kind: "whitelist", note: "  note  " })
      )
      assert.equal(whitelist.slugRuleManagement, true)
      assert.equal(calls[1].params.kind, "whitelist")
      assert.equal(calls[1].params.note, "note")

      const missingPattern = await moderationActions.slugRuleCreateAction(
        actionEvent({ kind: "blacklist" })
      )
      assert.equal(missingPattern.status, 400)
      assert.equal(missingPattern.data?.message, "invalid slug rule pattern")

      for (const [fields, message] of [
        [{ pattern: "" }, "invalid slug rule pattern"],
        [{ pattern: "x".repeat(4097) }, "invalid slug rule pattern"],
        [{ pattern: "ok", kind: "other" }, "invalid slug rule kind"]
      ] as const) {
        const result = await moderationActions.slugRuleCreateAction(actionEvent(fields))
        assert.equal(result.status, 400, message)
        assert.equal(result.data?.message, message)
      }

      const deleted = await moderationActions.slugRuleDeleteAction(
        actionEvent({ slugRuleId: 8 })
      )
      assert.equal(deleted.slugRuleManagement, true)

      const resolved = await moderationActions.moderationReviewResolveAction(
        actionEvent({
          reviewItemId: 12,
          outcome: "action_taken",
          resolutionNote: "  handled  "
        })
      )
      assert.equal(resolved.moderationReview, true)
      assert.equal(calls.at(-1)!.params.resolution_note, "handled")

      const emptyNote = await moderationActions.moderationReviewResolveAction(
        actionEvent({ reviewItemId: 12, outcome: "invalid_spam" })
      )
      assert.equal(emptyNote.moderationReview, true)
      assert.equal(calls.at(-1)!.params.resolution_note, null)

      const missingOutcome = await moderationActions.moderationReviewResolveAction(
        actionEvent({ reviewItemId: 12 })
      )
      assert.equal(missingOutcome.status, 400)
      assert.equal(missingOutcome.data?.message, "invalid moderation review resolution")

      for (const fields of [
        { reviewItemId: "", outcome: "no_action" },
        { reviewItemId: "abc", outcome: "no_action" },
        { reviewItemId: "1.5", outcome: "no_action" },
        { reviewItemId: 0, outcome: "no_action" },
        { reviewItemId: -1, outcome: "no_action" },
        { reviewItemId: 12, outcome: "bad" },
        { reviewItemId: 12, outcome: "" }
      ]) {
        const result = await moderationActions.moderationReviewResolveAction(
          actionEvent(fields)
        )
        assert.equal(result.status, 400)
        assert.equal(result.data?.message, "invalid moderation review resolution")
      }
    })

    it("maps filter, slug rule, and moderation RPC failures", async () => {
      const cases: [string, Record<string, unknown>, string][] = [
        ["filterCreateAction", validFilterFields, "filter_create"],
        ["filterUpdateAction", { ...validFilterFields, filterId: 5 }, "filter_update"],
        ["filterDeleteAction", { filterId: 5 }, "filter_delete"],
        ["filterRestoreAction", { filterId: 5 }, "filter_restore"],
        ["slugRuleCreateAction", { pattern: "ok" }, "slug_rule_create"],
        ["slugRuleDeleteAction", { slugRuleId: 8 }, "slug_rule_delete"],
        [
          "moderationReviewResolveAction",
          { reviewItemId: 12, outcome: "no_action" },
          "moderation_review_resolve"
        ]
      ]
      for (const [name, fields, method] of cases) {
        const calls: RpcCall[] = []
        setModerationClient(calls, method)
        const result = await moderationActions[name](actionEvent(fields))
        assert.equal(result.status, 429, name)
      }
    })
  })

  describe("category settings admin actions", () => {
    const session = {
      session_token: SESSION_TOKEN,
      user_id: 41,
      created_at: "2026-01-01T00:00:00Z",
      expires_at: "2026-01-02T00:00:00Z",
      ip_address: CLIENT_IP,
      user_agent: "coverage",
      restricted: false
    }

    const categoryFields: Record<string, Record<string, unknown>> = {
      discussionAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        state: "enable"
      },
      templateAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        templatePageId: 91
      },
      licenseAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        inherit: false,
        license: "cc-by-sa-3.0",
        licenseOther: ""
      },
      ratingAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        inherit: false,
        enabled: true,
        permission: "members",
        visibility: "anonymous",
        ratingType: "plus_minus"
      },
      navigationAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        inherit: false,
        topBarPage: " nav:top ",
        sideBarPage: " nav:side "
      },
      themeAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        themeType: "custom",
        builtinId: 2,
        externalUrl: "https://example.test/theme.css",
        customCss: "body { color: red }"
      },
      autonumberAction: {
        siteId: SITE_ID,
        categoryId: CATEGORY_ID,
        expectedSettingsRevision: 7,
        enabled: true
      }
    }
    const actionNames = Object.keys(categoryFields)

    const setCategoryClient = (
      calls: RpcCall[],
      options: {
        sessionResult?: unknown
        failMethod?: string
        categoryResult?: unknown
      } = {}
    ) => {
      setClientHandler(calls, (method) => {
        if (method === "session_get") {
          return options.sessionResult === undefined ? session : options.sessionResult
        }
        if (method === "category_update") {
          if (options.failMethod === method) {
            throw Object.assign(new Error("rate limited"), {
              code: DEEPWELL_RATE_LIMITED
            })
          }
          return (
            options.categoryResult ?? { category_id: CATEGORY_ID, settings_revision: 8 }
          )
        }
        if (options.failMethod === method) {
          throw Object.assign(new Error("rate limited"), { code: DEEPWELL_RATE_LIMITED })
        }
        return { ok: true }
      })
    }

    it("returns form validation failures and missing-token refusals for every action", async () => {
      const calls: RpcCall[] = []
      setCategoryClient(calls)

      for (const name of actionNames) {
        const invalid = await categoryActions[name](actionEvent({}))
        assert.equal(invalid.status, 400, `${name} invalid form`)
      }

      for (const name of actionNames) {
        const missing = await categoryActions[name](
          actionEvent(categoryFields[name], null)
        )
        assert.equal(missing.status, 401, `${name} missing token`)
      }
    })

    it("shapes success RPCs for category actions and category variants", async () => {
      const calls: RpcCall[] = []
      setCategoryClient(calls)

      for (const name of actionNames) {
        calls.length = 0
        const result = await categoryActions[name](actionEvent(categoryFields[name]))
        assert.equal(result.form !== undefined, true, name)
        assert.equal((result.form as { valid?: boolean }).valid, true, name)
        assert.deepEqual(
          calls.map((call) => call.method),
          ["session_get", "category_update"],
          name
        )
        assert.deepEqual(calls[1].context, {
          sessionToken: SESSION_TOKEN,
          siteId: SITE_ID
        })
      }

      calls.length = 0
      await categoryActions.discussionAction(
        actionEvent({
          ...categoryFields.discussionAction,
          state: "default"
        })
      )
      assert.equal(calls[1].params.per_page_discussion, null)
      calls.length = 0
      await categoryActions.discussionAction(
        actionEvent({ ...categoryFields.discussionAction, state: "disable" })
      )
      assert.equal(calls[1].params.per_page_discussion, false)

      calls.length = 0
      const inheritedRating = await categoryActions.ratingAction(
        actionEvent({ ...categoryFields.ratingAction, inherit: true })
      )
      assert.equal(inheritedRating.form !== undefined, true)
      assert.equal(calls[1].params.rating_enabled, null)
      assert.equal(calls[1].params.rating_permission, null)
      assert.equal(calls[1].params.rating_visibility, null)
      assert.equal(calls[1].params.rating_type, null)

      calls.length = 0
      await categoryActions.licenseAction(
        actionEvent({
          ...categoryFields.licenseAction,
          license: "other",
          licenseOther: "  custom license  "
        })
      )
      assert.equal(calls[1].params.license, "other")
      assert.equal(calls[1].params.license_other, "  custom license  ")
      calls.length = 0
      await categoryActions.licenseAction(
        actionEvent({ ...categoryFields.licenseAction, inherit: true })
      )
      assert.equal(calls[1].params.license, null)
      assert.equal(calls[1].params.license_other, null)

      calls.length = 0
      await categoryActions.navigationAction(
        actionEvent({ ...categoryFields.navigationAction, inherit: true })
      )
      assert.equal(calls[1].params.top_bar_page, null)
      assert.equal(calls[1].params.side_bar_page, null)
      calls.length = 0
      await categoryActions.navigationAction(actionEvent(categoryFields.navigationAction))
      assert.equal(calls[1].params.top_bar_page, "nav:top")
      assert.equal(calls[1].params.side_bar_page, "nav:side")

      const themeCases: [string, Record<string, unknown>, unknown][] = [
        [
          "built_in",
          { themeType: "built_in", builtinId: 2 },
          { type: "built_in", id: 2 }
        ],
        [
          "external",
          { themeType: "external", externalUrl: "https://example.test/t.css" },
          { type: "external", url: "https://example.test/t.css" }
        ],
        [
          "custom",
          { themeType: "custom", customCss: "body {}" },
          { type: "custom", css: "body {}" }
        ],
        ["inherit", { themeType: "inherit" }, { type: "inherit" }]
      ]
      for (const [label, overrides, expected] of themeCases) {
        calls.length = 0
        const result = await categoryActions.themeAction(
          actionEvent({ ...categoryFields.themeAction, ...overrides })
        )
        assert.equal(result.form !== undefined, true, label)
        assert.deepEqual(calls[1].params.theme, expected, label)
      }
    })

    it("maps site mismatches, missing sessions, and RPC failures", async () => {
      const calls: RpcCall[] = []
      setCategoryClient(calls)

      for (const name of actionNames) {
        calls.length = 0
        const result = await categoryActions[name](
          actionEvent({ ...categoryFields[name], siteId: SITE_ID + 1 })
        )
        assert.equal(result.status, 403, `${name} mismatch`)
      }

      setCategoryClient(calls, { sessionResult: null })
      for (const name of actionNames) {
        const result = await categoryActions[name](actionEvent(categoryFields[name]))
        assert.equal(result.status, 401, `${name} missing session`)
      }

      for (const name of actionNames) {
        const callsWithFailure: RpcCall[] = []
        setCategoryClient(callsWithFailure, { failMethod: "category_update" })
        const result = await categoryActions[name](actionEvent(categoryFields[name]))
        assert.equal(result.status, 429, `${name} rpc failure`)
      }
    })
  })

  describe("site settings import and export routes", () => {
    const siteHeaders = {
      "X-Wikijump-Site-Id": String(SITE_ID),
      "X-Wikijump-Site-Slug": "Test Site!!"
    }

    const importEvent = (formData: FormData, locals: Record<string, unknown>) => ({
      request: new Request("https://wikijump.test/-/admin/site-settings-import", {
        method: "POST",
        body: formData,
        headers: siteHeaders
      }),
      locals,
      getClientAddress: () => CLIENT_IP
    })

    it("rejects malformed import payloads and missing documents", async () => {
      const calls: RpcCall[] = []
      setClientHandler(calls, () => ({ snapshot: "", applied_categories: [] }))

      const badRequest = {
        headers: new Headers(siteHeaders),
        formData: async () => {
          throw new Error("malformed")
        }
      } as unknown as Request
      const malformed = await importPost({
        request: badRequest,
        locals: {},
        getClientAddress: () => CLIENT_IP
      })
      assert.equal(malformed.status, 400)
      assert.equal(malformed.headers.get("cache-control"), "no-store")
      assert.equal((await malformed.json()).error, "Invalid multipart form data")

      const missingForm = new FormData()
      missingForm.set("document", "not-a-file")
      const missing = await importPost(importEvent(missingForm, {}))
      assert.equal(missing.status, 400)
      assert.equal((await missing.json()).error, "Missing settings document")
      assert.equal(calls.length, 0)
    })

    it("imports settings documents with filtered categories and nullable fields", async () => {
      const calls: RpcCall[] = []
      setClientHandler(calls, (method) => {
        if (method === "site_settings_import") {
          return {
            snapshot: "00ff",
            applied_categories: ["general", 5],
            failed_category: "security",
            failed_field: "title",
            error: "oops"
          }
        }
        return undefined
      })

      const formData = new FormData()
      formData.set(
        "document",
        new File(["[general]\n"], "settings.toml", { type: "application/toml" })
      )
      formData.append("category", "general")
      formData.append("category", "")
      formData.append("category", new File(["x"], "ignored.txt"))
      const response = await importPost({
        ...importEvent(formData, {}),
        getClientAddress: () => CLIENT_IP
      })
      assert.equal(response.status, 200)
      assert.equal(response.headers.get("cache-control"), "no-store")
      const body = (await response.json()) as Record<string, unknown>
      assert.equal(body.snapshot, Buffer.from("00ff", "hex").toString("base64"))
      assert.deepEqual(body.applied_categories, ["general"])
      assert.equal(body.failed_category, "security")
      assert.equal(body.failed_field, "title")
      assert.equal(body.error, "oops")
      assert.equal(calls[0].method, "site_settings_import")
      assert.deepEqual(calls[0].params.categories, ["general"])
      assert.equal(calls[0].params.site, SITE_ID)
      assert.equal(calls[0].params.ip_address, CLIENT_IP)
      assert.equal(
        calls[0].params.document,
        Buffer.from("[general]\n", "utf8").toString("hex")
      )
      assert.deepEqual(calls[0].context, { siteId: SITE_ID })

      const minimalForm = new FormData()
      minimalForm.set("document", new File([""], "empty.toml"))
      const storedContext = { sessionToken: "stored", siteId: 99 }
      setClientHandler(calls, () => ({ snapshot: "", applied_categories: [] }))
      const minimal = await importPost(
        importEvent(minimalForm, { requestContext: storedContext })
      )
      assert.equal(minimal.status, 200)
      const minimalBody = (await minimal.json()) as Record<string, unknown>
      assert.deepEqual(minimalBody, {
        snapshot: "",
        applied_categories: [],
        failed_category: null,
        failed_field: null,
        error: null
      })
      assert.equal(calls.at(-1)!.params.categories, undefined)
      assert.deepEqual(calls.at(-1)!.context, {
        sessionToken: "stored",
        siteId: SITE_ID
      })
    })

    it("maps import errors to refusals and rethrows unknown failures", async () => {
      const formData = new FormData()
      formData.set("document", new File(["[general]\n"], "settings.toml"))
      const cases: [number, number][] = [
        [401, DEEPWELL_NOT_AUTHENTICATED],
        [401, DEEPWELL_SESSION_INVALID],
        [403, DEEPWELL_PERMISSION_DENIED],
        [429, DEEPWELL_RATE_LIMITED]
      ]
      for (const [status, code] of cases) {
        setClientHandler([], () => {
          throw Object.assign(new Error("rpc failed"), { code })
        })
        const response = await importPost(importEvent(formData, {}))
        assert.equal(response.status, status)
        assert.equal(response.headers.get("cache-control"), "no-store")
        await response.text()
      }

      setClientHandler([], () => {
        throw new Error("transport exploded")
      })
      await assert.rejects(importPost(importEvent(formData, {})), /transport exploded/)
    })

    it("exports settings with category filtering and normalized filenames", async () => {
      const calls: RpcCall[] = []
      let document = "[general]\n"
      setClientHandler(calls, () => ({
        document: Buffer.from(document, "utf8").toString("hex"),
        categories: ["general"]
      }))

      const exportUrl = new URL(
        "https://wikijump.test/-/admin/site-settings-export?category=general&category=&category=security"
      )
      const response = await exportGet({
        request: new Request(exportUrl, { headers: siteHeaders }),
        locals: {},
        getClientAddress: () => CLIENT_IP,
        url: exportUrl
      })
      assert.equal(response.status, 200)
      assert.equal(await response.text(), document)
      assert.equal(response.headers.get("cache-control"), "no-store")
      assert.equal(
        response.headers.get("content-disposition"),
        'attachment; filename="test-site-settings.toml"'
      )
      assert.equal(response.headers.get("content-length"), document.length.toString())
      assert.equal(
        response.headers.get("content-type"),
        "application/toml; charset=utf-8"
      )
      assert.equal(calls[0].method, "site_settings_export")
      assert.deepEqual(calls[0].params.categories, ["general", "security"])
      assert.equal(calls[0].params.site, SITE_ID)
      assert.equal(calls[0].params.ip_address, CLIENT_IP)
      assert.deepEqual(calls[0].context, { siteId: SITE_ID })

      const noCategoryUrl = new URL(
        "https://wikijump.test/-/admin/site-settings-export?category="
      )
      document = "x"
      const fallbackResponse = await exportGet({
        request: new Request(noCategoryUrl, {
          headers: { ...siteHeaders, "X-Wikijump-Site-Slug": "!!!" }
        }),
        locals: { requestContext: { sessionToken: "stored", siteId: 99 } },
        getClientAddress: () => CLIENT_IP,
        url: noCategoryUrl
      })
      assert.equal(fallbackResponse.status, 200)
      assert.equal(
        fallbackResponse.headers.get("content-disposition"),
        `attachment; filename="site-${SITE_ID}-settings.toml"`
      )
      assert.equal(calls.at(-1)!.params.categories, undefined)
      assert.deepEqual(calls.at(-1)!.context, {
        sessionToken: "stored",
        siteId: SITE_ID
      })
    })

    it("maps export errors to refusals and rethrows unknown failures", async () => {
      const url = new URL("https://wikijump.test/-/admin/site-settings-export")
      const cases: [number, number][] = [
        [401, DEEPWELL_NOT_AUTHENTICATED],
        [401, DEEPWELL_SESSION_INVALID],
        [403, DEEPWELL_PERMISSION_DENIED],
        [429, DEEPWELL_RATE_LIMITED]
      ]
      for (const [status, code] of cases) {
        setClientHandler([], () => {
          throw Object.assign(new Error("rpc failed"), { code })
        })
        const response = await exportGet({
          request: new Request(url, { headers: siteHeaders }),
          locals: {},
          getClientAddress: () => CLIENT_IP,
          url
        })
        assert.equal(response.status, status)
        assert.equal(response.headers.get("cache-control"), "no-store")
        assert.match(await response.text(), /\n$/u)
      }

      setClientHandler([], () => {
        throw new Error("transport exploded")
      })
      await assert.rejects(
        exportGet({
          request: new Request(url, { headers: siteHeaders }),
          locals: {},
          getClientAddress: () => CLIENT_IP,
          url
        }),
        /transport exploded/
      )
    })
  })
})
