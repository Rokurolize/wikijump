import assert from "node:assert/strict"
import { createHash } from "node:crypto"
import { createServer } from "node:http"
import type { AddressInfo } from "node:net"
import test from "node:test"

import {
  WIKIDOT_STYLE_FRAME_SCRIPT,
  buildWikidotStyleFrameHtml
} from "../src/lib/wikidot/wikidot-styleframe.ts"
import { auditedExternalAssetOrigins } from "../src/lib/server/audited-external-asset-origins.ts"

const {
  applyStaticSecurityHeaders,
  applyStaticSecurityHeadersToNodeResponse,
  materializeSiteCsp
} = await import("../src/lib/server/security-headers.ts")

const CSP_QUOTED_SOURCES = new Set([
  "self",
  "unsafe-eval",
  "unsafe-hashes",
  "unsafe-inline",
  "none",
  "strict-dynamic",
  "report-sample",
  "report-sha256",
  "report-sha384",
  "report-sha512",
  "wasm-unsafe-eval",
  "script"
])

const serializeCspDirectives = (directives: object) => {
  const header: string[] = []
  for (const [name, value] of Object.entries(directives)) {
    if (!value) continue
    const parts = [name]
    if (Array.isArray(value)) {
      for (const source of value as string[]) {
        parts.push(
          CSP_QUOTED_SOURCES.has(source) || /^(?:nonce|sha\d{3})-/u.test(source)
            ? `'${source}'`
            : source
        )
      }
    }
    header.push(parts.join(" "))
  }
  return header.join("; ")
}

test("permits only the two same-origin Wikidot compatibility frames", () => {
  for (const pathname of [
    "/-/wikidot-interwiki/interwikiFrame.html",
    "/-/wikidot-interwiki/styleFrame.html"
  ]) {
    const response = new Response("")
    applyStaticSecurityHeaders(response, pathname, undefined, "local")
    assert.equal(response.headers.get("x-frame-options"), "SAMEORIGIN")
    assert.match(
      response.headers.get("content-security-policy") ?? "",
      /frame-ancestors 'self'/u
    )
  }
})

test("permits the interwiki frame's required inline presentation", () => {
  const interwiki = new Response("")
  applyStaticSecurityHeaders(
    interwiki,
    "/-/wikidot-interwiki/interwikiFrame.html",
    undefined,
    "local"
  )
  assert.match(
    interwiki.headers.get("content-security-policy") ?? "",
    /style-src(?: 'self')? 'unsafe-inline'/u
  )
  assert.match(
    interwiki.headers.get("content-security-policy") ?? "",
    /style-src 'self'/u
  )
  assert.match(interwiki.headers.get("content-security-policy") ?? "", /font-src 'self'/u)
})

test("interwiki frame uses only the audited external style and font origins", () => {
  const interwiki = new Response("")
  applyStaticSecurityHeaders(
    interwiki,
    "/-/wikidot-interwiki/interwikiFrame.html",
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost"
  )
  const policy = interwiki.headers.get("content-security-policy") ?? ""
  const directiveSources = (name: string) => {
    const directive = policy
      .split(";")
      .map((value) => value.trim())
      .find((value) => value.startsWith(`${name} `))
    return directive?.split(/\s+/u).slice(1) ?? []
  }

  for (const origin of auditedExternalAssetOrigins("styles")) {
    assert.ok(
      directiveSources("style-src").includes(origin),
      `style-src must include ${origin}`
    )
  }
  for (const origin of auditedExternalAssetOrigins("fonts")) {
    assert.ok(
      directiveSources("font-src").includes(origin),
      `font-src must include ${origin}`
    )
  }
  assert.deepEqual(directiveSources("script-src"), ["'unsafe-inline'"])
  assert.ok(!policy.includes("https://example.invalid"))
})

test("styleFrame permits its fixed script and inline-style compatibility", () => {
  const styleFrame = new Response("")
  applyStaticSecurityHeaders(
    styleFrame,
    "/-/wikidot-interwiki/styleFrame.html",
    undefined,
    "local"
  )
  const policy = styleFrame.headers.get("content-security-policy") ?? ""
  const scriptHash = createHash("sha256")
    .update(WIKIDOT_STYLE_FRAME_SCRIPT)
    .digest("base64")
  assert.equal(
    policy,
    `default-src 'none'; script-src 'sha256-${scriptHash}'; style-src 'unsafe-inline'; frame-ancestors 'self'`
  )
  assert.ok(
    buildWikidotStyleFrameHtml().includes(
      `<script>${WIKIDOT_STYLE_FRAME_SCRIPT}</script>`
    )
  )
  assert.doesNotMatch(policy, /script-src[^;]*unsafe-inline/u)
  assert.doesNotMatch(policy, /style-src[^;]*https?:/u)
})

test("interwiki frame admits localized themes from the current site's file origin", () => {
  const interwiki = new Response("")
  applyStaticSecurityHeaders(
    interwiki,
    "/-/wikidot-interwiki/interwikiFrame.html",
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost"
  )
  const policy = interwiki.headers.get("content-security-policy") ?? ""
  for (const directive of ["style-src", "font-src", "img-src"]) {
    assert.match(
      policy,
      new RegExp(
        `${directive} [^;]*https://scp-wiki\\.wjfiles\\.localhost(?:[ ;]|$)`,
        "u"
      )
    )
  }
  assert.doesNotMatch(policy, /wikijump-current-site\.invalid/u)
  // The only wikidot.com origins allowed in the global style-src are the
  // audited stylesheet hosts (pokm / scp-wiki-cn / the two Wanderers Library
  // dustjacket hosts); no other wikidot.com host may leak into the interwiki
  // frame policy.
  assert.doesNotMatch(
    policy,
    /https:\/\/(?!pokm\.wikidot\.com|scp-wiki-cn\.wikidot\.com|wanderers-library(?:-pl)?\.wikidot\.com)[^ ;]*wikidot\.com/u
  )
})

test("keeps ordinary pages unframeable", () => {
  const response = new Response("", {
    headers: { "content-security-policy": "frame-ancestors 'none'" }
  })
  applyStaticSecurityHeaders(response, "/scp-9506")
  assert.equal(response.headers.get("x-frame-options"), "DENY")
  assert.equal(response.headers.get("content-security-policy"), "frame-ancestors 'none'")
})

test("materializes an exact current-site file origin", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "default-src 'self'; img-src 'self' https://wikijump-current-site.invalid; style-src 'self' https://wikijump-current-site.invalid"
    }
  })
  materializeSiteCsp(response, "scp-wiki", "local")
  const policy = response.headers.get("content-security-policy") ?? ""
  assert.match(policy, /https:\/\/scp-wiki\.wjfiles\.localhost/u)
  assert.doesNotMatch(policy, /wikijump-current-site\.invalid|\*\.wjfiles/u)
})

test("materializes the current site file and main origins inside media-src", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "media-src 'self' https://wikijump-current-site.invalid https://wikijump-current-site-main.invalid"
    }
  })
  materializeSiteCsp(response, "scp-wiki", "local")
  assert.equal(
    response.headers.get("content-security-policy"),
    "media-src 'self' https://scp-wiki.wjfiles.localhost https://scp-wiki.wikijump.localhost"
  )
})

test("preserves the canonical and request-port forms of the current-site file CSP origin", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "img-src 'self' https://wikijump-current-site.invalid; style-src 'self' https://wikijump-current-site.invalid"
    }
  })
  materializeSiteCsp(
    response,
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost:18443"
  )
  assert.equal(
    response.headers.get("content-security-policy"),
    "img-src 'self' https://scp-wiki.wjfiles.localhost https://scp-wiki.wjfiles.localhost:18443; style-src 'self' https://scp-wiki.wjfiles.localhost https://scp-wiki.wjfiles.localhost:18443"
  )
})

test("uses exact-host any-port forms for the local mirror file CSP origins at alternate ports", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "style-src 'self' https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost https://scp-jp.wjfiles.localhost"
    }
  })
  materializeSiteCsp(
    response,
    "scpaiueouiuiuiui",
    "local",
    "https://scpaiueouiuiuiui.wikijump.localhost:28443"
  )
  assert.equal(
    response.headers.get("content-security-policy"),
    "style-src 'self' https://scpaiueouiuiuiui.wjfiles.localhost https://scpaiueouiuiuiui.wjfiles.localhost:28443 https://scp-wiki.wjfiles.localhost:* https://scp-jp.wjfiles.localhost:*"
  )
})

test("keeps exact current-site forms beside exact-host mirror wildcards at a rehearsal port", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "img-src 'self' https://wikijump-current-site.invalid; style-src 'self' https://scp-wiki.wjfiles.localhost https://scp-jp.wjfiles.localhost"
    }
  })
  materializeSiteCsp(
    response,
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost:18560"
  )
  assert.equal(
    response.headers.get("content-security-policy"),
    "img-src 'self' https://scp-wiki.wjfiles.localhost https://scp-wiki.wjfiles.localhost:18560; style-src 'self' https://scp-wiki.wjfiles.localhost:* https://scp-jp.wjfiles.localhost:*"
  )
})

test("admits the configured files port when the request arrives on another port", () => {
  const previous = process.env.WIKIJUMP_HTTPS_PORT
  process.env.WIKIJUMP_HTTPS_PORT = "28443"
  try {
    const response = new Response("", {
      headers: {
        "content-security-policy":
          "style-src 'self' https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost https://scp-jp.wjfiles.localhost"
      }
    })
    materializeSiteCsp(
      response,
      "scp-jp-sigma10",
      "local",
      "https://codex-wsl-maintenance.example:8443"
    )
    assert.equal(
      response.headers.get("content-security-policy"),
      "style-src 'self' https://scp-jp-sigma10.wjfiles.localhost:28443 https://scp-jp-sigma10.wjfiles.localhost:8443 https://scp-wiki.wjfiles.localhost:* https://scp-jp.wjfiles.localhost:*"
    )
  } finally {
    if (previous === undefined) delete process.env.WIKIJUMP_HTTPS_PORT
    else process.env.WIKIJUMP_HTTPS_PORT = previous
  }
})

test("does not copy a plain-http request port into https csp origins", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "img-src 'self' https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost"
    }
  })
  materializeSiteCsp(response, "scp-wiki", "local", "http://127.0.0.1:18443")
  assert.equal(
    response.headers.get("content-security-policy"),
    "img-src 'self' https://scp-wiki.wjfiles.localhost"
  )
})

test("materializes the viewed site's own files origin in font-src (sigma-10)", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "font-src 'self' data: https://wikijump-current-site.invalid; style-src 'self' https://wikijump-current-site.invalid; img-src 'self' https://wikijump-current-site.invalid"
    }
  })
  materializeSiteCsp(
    response,
    "scp-jp-sigma10",
    "local",
    "https://scp-jp-sigma10.wikijump.localhost:28443"
  )
  assert.equal(
    response.headers.get("content-security-policy"),
    "font-src 'self' data: https://scp-jp-sigma10.wjfiles.localhost https://scp-jp-sigma10.wjfiles.localhost:28443; style-src 'self' https://scp-jp-sigma10.wjfiles.localhost https://scp-jp-sigma10.wjfiles.localhost:28443; img-src 'self' https://scp-jp-sigma10.wjfiles.localhost https://scp-jp-sigma10.wjfiles.localhost:28443"
  )
})

test("materializes the viewed site's main-domain origin in style/font/img sources (sigma-10)", () => {
  const previousPort = process.env.WIKIJUMP_HTTPS_PORT
  const previousMainDomain = process.env.WIKIJUMP_MAIN_DOMAIN
  process.env.WIKIJUMP_HTTPS_PORT = "28443"
  process.env.WIKIJUMP_MAIN_DOMAIN = "localhost"
  try {
    const response = new Response("", {
      headers: {
        "content-security-policy":
          "font-src 'self' data: https://wikijump-current-site-main.invalid; style-src 'self' https://wikijump-current-site-main.invalid; img-src 'self' https://wikijump-current-site-main.invalid"
      }
    })
    materializeSiteCsp(
      response,
      "scp-jp-sigma10",
      "local",
      "https://codex-wsl-maintenance.example:8443"
    )
    assert.equal(
      response.headers.get("content-security-policy"),
      "font-src 'self' data: https://scp-jp-sigma10.localhost:28443 https://scp-jp-sigma10.localhost:8443; style-src 'self' https://scp-jp-sigma10.localhost:28443 https://scp-jp-sigma10.localhost:8443; img-src 'self' https://scp-jp-sigma10.localhost:28443 https://scp-jp-sigma10.localhost:8443"
    )
    assert.doesNotMatch(
      response.headers.get("content-security-policy") ?? "",
      /wikijump-current-site/u
    )
  } finally {
    if (previousPort === undefined) delete process.env.WIKIJUMP_HTTPS_PORT
    else process.env.WIKIJUMP_HTTPS_PORT = previousPort
    if (previousMainDomain === undefined) delete process.env.WIKIJUMP_MAIN_DOMAIN
    else process.env.WIKIJUMP_MAIN_DOMAIN = previousMainDomain
  }
})

test("materializes the cross-site re-owned mirror origins in style/font/img sources (scp-jp)", () => {
  // A page viewed on Sigma-10 whose hosted CSS/code is owned by the scp-jp
  // site re-owns to that site's authorities at render; both must be usable.
  const previousPort = process.env.WIKIJUMP_HTTPS_PORT
  const previousMainDomain = process.env.WIKIJUMP_MAIN_DOMAIN
  process.env.WIKIJUMP_HTTPS_PORT = "28443"
  process.env.WIKIJUMP_MAIN_DOMAIN = "localhost"
  try {
    const response = new Response("", {
      headers: {
        "content-security-policy":
          "font-src 'self' data: https://scp-wiki.wjfiles.localhost https://scp-jp.wjfiles.localhost https://scp-wiki.localhost https://scp-jp.localhost; style-src 'self' https://scp-wiki.wjfiles.localhost https://scp-jp.wjfiles.localhost https://scp-wiki.localhost https://scp-jp.localhost; img-src 'self' https://scp-wiki.wjfiles.localhost https://scp-jp.wjfiles.localhost https://scp-wiki.localhost https://scp-jp.localhost"
      }
    })
    materializeSiteCsp(
      response,
      "scp-jp-sigma10",
      "local",
      "https://scp-jp-sigma10.localhost:8443"
    )
    assert.equal(
      response.headers.get("content-security-policy"),
      "font-src 'self' data: https://scp-wiki.wjfiles.localhost:* https://scp-jp.wjfiles.localhost:* https://scp-wiki.localhost:* https://scp-jp.localhost:*; style-src 'self' https://scp-wiki.wjfiles.localhost:* https://scp-jp.wjfiles.localhost:* https://scp-wiki.localhost:* https://scp-jp.localhost:*; img-src 'self' https://scp-wiki.wjfiles.localhost:* https://scp-jp.wjfiles.localhost:* https://scp-wiki.localhost:* https://scp-jp.localhost:*"
    )
  } finally {
    if (previousPort === undefined) delete process.env.WIKIJUMP_HTTPS_PORT
    else process.env.WIKIJUMP_HTTPS_PORT = previousPort
    if (previousMainDomain === undefined) delete process.env.WIKIJUMP_MAIN_DOMAIN
    else process.env.WIKIJUMP_MAIN_DOMAIN = previousMainDomain
  }
})

test("leaves local mirror file origins unchanged when no request port is known", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy":
        "style-src 'self' https://wikijump-current-site.invalid https://scp-wiki.wjfiles.localhost"
    }
  })
  materializeSiteCsp(response, "scp-wiki", "local")
  assert.equal(
    response.headers.get("content-security-policy"),
    "style-src 'self' https://scp-wiki.wjfiles.localhost"
  )
})

test("the local development stack materializes its own files host", () => {
  const previous = process.env.WIKIJUMP_FILES_DOMAIN
  process.env.WIKIJUMP_FILES_DOMAIN = "wjfiles.dev.localhost"
  try {
    const response = new Response("", {
      headers: {
        "content-security-policy": "img-src 'self' https://wikijump-current-site.invalid"
      }
    })
    materializeSiteCsp(
      response,
      "scp-wiki",
      "local",
      "https://scp-wiki.wikijump.dev.localhost:18443"
    )
    assert.equal(
      response.headers.get("content-security-policy"),
      "img-src 'self' https://scp-wiki.wjfiles.dev.localhost https://scp-wiki.wjfiles.dev.localhost:18443"
    )
  } finally {
    if (previous === undefined) delete process.env.WIKIJUMP_FILES_DOMAIN
    else process.env.WIKIJUMP_FILES_DOMAIN = previous
  }
})

test("does not materialize untrusted site slugs", () => {
  const response = new Response("", {
    headers: {
      "content-security-policy": "img-src https://wikijump-current-site.invalid"
    }
  })
  materializeSiteCsp(response, "scp-wiki.evil", "local")
  assert.equal(
    response.headers.get("content-security-policy"),
    "img-src https://wikijump-current-site.invalid"
  )
})

test("replaces only an exact CSP source token", () => {
  const prefixed = `https://evil.example/https://wikijump-current-site.invalid`
  const suffixed = `https://wikijump-current-site.invalid.evil.example`
  const response = new Response("", {
    headers: {
      "content-security-policy": `img-src ${prefixed} https://wikijump-current-site.invalid ${suffixed}`
    }
  })
  materializeSiteCsp(response, "scp-wiki", "local")
  assert.equal(
    response.headers.get("content-security-policy"),
    `img-src ${prefixed} https://scp-wiki.wjfiles.localhost ${suffixed}`
  )
})

test("node compatibility responses receive the same local frame policy", () => {
  const headers = new Map()
  const response = {
    setHeader(name: string, value: string) {
      headers.set(name, value)
    },
    removeHeader(name: string) {
      headers.delete(name)
    }
  }
  applyStaticSecurityHeadersToNodeResponse(
    response,
    "/-/wikidot-interwiki/styleFrame.html",
    "local"
  )
  assert.equal(headers.get("x-frame-options"), "SAMEORIGIN")
  assert.match(headers.get("content-security-policy")!, /frame-ancestors 'self'/u)
})

test("reads the frame-policy environment at call time", () => {
  const previousFramerailEnvironment = process.env.FRAMERAIL_ENV
  try {
    process.env.FRAMERAIL_ENV = "local"
    const localResponse = new Response("")
    applyStaticSecurityHeaders(localResponse, "/-/wikidot-interwiki/styleFrame.html")
    assert.equal(localResponse.headers.get("x-frame-options"), "SAMEORIGIN")

    process.env.FRAMERAIL_ENV = "prod"
    const productionResponse = new Response("")
    applyStaticSecurityHeaders(productionResponse, "/-/wikidot-interwiki/styleFrame.html")
    assert.equal(productionResponse.headers.get("x-frame-options"), "SAMEORIGIN")
  } finally {
    if (previousFramerailEnvironment === undefined) delete process.env.FRAMERAIL_ENV
    else process.env.FRAMERAIL_ENV = previousFramerailEnvironment
  }
})

test("permits styleFrame framing in dev and prod with its tight CSP", () => {
  for (const deploymentEnvironment of ["dev", "prod"] as const) {
    const response = new Response("")
    applyStaticSecurityHeaders(
      response,
      "/-/wikidot-interwiki/styleFrame.html",
      undefined,
      deploymentEnvironment
    )
    assert.equal(response.headers.get("x-frame-options"), "SAMEORIGIN")
    const policy = response.headers.get("content-security-policy") ?? ""
    assert.match(policy, /script-src 'sha256-/u)
    assert.match(policy, /frame-ancestors 'self'/u)
  }
  const headers = new Map<string, string>()
  applyStaticSecurityHeadersToNodeResponse(
    {
      setHeader(name: string, value: string) {
        headers.set(name, value)
      },
      removeHeader(name: string) {
        headers.delete(name)
      }
    },
    "/-/wikidot-interwiki/styleFrame.html",
    "prod"
  )
  assert.equal(headers.get("x-frame-options"), "SAMEORIGIN")
})

test("keeps standard and lookalike paths unframeable in every environment", () => {
  const paths = [
    "/",
    "/api/pages",
    "/scp-9506",
    "/styleFrame.html.bak",
    "/x/styleFrame.html/y",
    "/-/wikidot-interwiki/styleFrame.html.bak",
    "/-/wikidot-interwiki/styleFrame.html/extra",
    "/-/wikidot-interwiki/styleframe.html"
  ]
  for (const deploymentEnvironment of ["local", "dev", "prod"] as const) {
    for (const pathname of paths) {
      const response = new Response("")
      applyStaticSecurityHeaders(response, pathname, undefined, deploymentEnvironment)
      assert.equal(response.headers.get("x-frame-options"), "DENY", pathname)
      assert.equal(response.headers.get("content-security-policy"), null, pathname)
    }
  }
})

test("interwiki frame admits both local mirror file origins on the default port", () => {
  const interwiki = new Response("")
  applyStaticSecurityHeaders(
    interwiki,
    "/-/wikidot-interwiki/interwikiFrame.html",
    "scp-jp",
    "local",
    "https://scp-jp.wikijump.localhost"
  )
  const policy = interwiki.headers.get("content-security-policy") ?? ""
  const directiveSources = (name: string) => {
    const directive = policy
      .split(";")
      .map((value) => value.trim())
      .find((value) => value.startsWith(`${name} `))
    return directive?.split(/\s+/u).slice(1) ?? []
  }
  for (const directive of ["style-src", "font-src", "img-src"]) {
    for (const origin of [
      "https://scp-wiki.wjfiles.localhost",
      "https://scp-jp.wjfiles.localhost"
    ]) {
      assert.ok(
        directiveSources(directive).includes(origin),
        `${directive} must include ${origin}`
      )
    }
  }
})

test("interwiki frame carries exact-host mirror wildcards at the stafflab port", () => {
  const interwiki = new Response("")
  applyStaticSecurityHeaders(
    interwiki,
    "/-/wikidot-interwiki/interwikiFrame.html",
    "scp-jp",
    "local",
    "https://scp-jp.wikijump.localhost:28443"
  )
  const policy = interwiki.headers.get("content-security-policy") ?? ""
  const directiveSources = (name: string) => {
    const directive = policy
      .split(";")
      .map((value) => value.trim())
      .find((value) => value.startsWith(`${name} `))
    return directive?.split(/\s+/u).slice(1) ?? []
  }
  for (const directive of ["style-src", "font-src", "img-src"]) {
    for (const origin of [
      "https://scp-wiki.wjfiles.localhost:*",
      "https://scp-jp.wjfiles.localhost:*"
    ]) {
      assert.ok(
        directiveSources(directive).includes(origin),
        `${directive} must include ${origin}`
      )
    }
    for (const origin of [
      "https://scp-jp.wjfiles.localhost",
      "https://scp-jp.wjfiles.localhost:28443",
      "https://scp-jp.wikijump.localhost",
      "https://scp-jp.wikijump.localhost:28443"
    ]) {
      assert.ok(
        directiveSources(directive).includes(origin),
        `${directive} preserves the current-site ${origin} origin`
      )
    }
    assert(
      !directiveSources(directive).some((source) =>
        /\*\.(?:wjfiles|wikijump)\.localhost/u.test(source)
      ),
      `${directive} must not admit local subdomain wildcards`
    )
  }
})

test("interwiki frame carries exact-host mirror wildcards at a rehearsal port", () => {
  const interwiki = new Response("")
  applyStaticSecurityHeaders(
    interwiki,
    "/-/wikidot-interwiki/interwikiFrame.html",
    "scp-wiki",
    "local",
    "https://scp-wiki.wikijump.localhost:18560"
  )
  const policy = interwiki.headers.get("content-security-policy") ?? ""
  assert.match(
    policy,
    /style-src [^;]*https:\/\/scp-jp\.wjfiles\.localhost:\*(?:[ ;]|$)/u
  )
  assert.match(policy, /img-src [^;]*https:\/\/scp-jp\.wjfiles\.localhost:\*(?:[ ;]|$)/u)
  assert.match(
    policy,
    /img-src [^;]*https:\/\/scp-wiki\.wjfiles\.localhost:18560(?:[ ;]|$)/u
  )
  assert.doesNotMatch(
    policy,
    /(?:style|font|img|frame)-src [^;]*\*\.(?:wjfiles|wikijump)\.localhost/u
  )
})

test("keeps the interwiki frame policy unchanged outside local deployments", () => {
  const styleSources = auditedExternalAssetOrigins("styles").join(" ")
  const fontSources = auditedExternalAssetOrigins("fonts").join(" ")
  const expected =
    `default-src 'none'; script-src 'unsafe-inline'; ` +
    `style-src 'self' 'unsafe-inline' https://wikijump-current-site.invalid https://wikijump-current-site-main.invalid ${styleSources}; ` +
    `font-src 'self' data: https://wikijump-current-site.invalid https://wikijump-current-site-main.invalid ${fontSources}; ` +
    `img-src 'self' data: https://wikijump-current-site.invalid https://wikijump-current-site-main.invalid https://*.wdfiles.com https://cdn.scpwiki.com https://d3g0gp89917ko0.cloudfront.net https://scp-jp.github.io; ` +
    `frame-ancestors 'self'`
  for (const deploymentEnvironment of ["dev", "prod"] as const) {
    const interwiki = new Response("")
    applyStaticSecurityHeaders(
      interwiki,
      "/-/wikidot-interwiki/interwikiFrame.html",
      undefined,
      deploymentEnvironment
    )
    assert.equal(interwiki.headers.get("content-security-policy"), expected)
  }
})

test("keeps the materialized full local CSP within Node's response-header limit", async (t) => {
  const previousEnv = {
    FRAMERAIL_ENV: process.env.FRAMERAIL_ENV,
    WIKIJUMP_HTTPS_PORT: process.env.WIKIJUMP_HTTPS_PORT,
    WIKIJUMP_MAIN_DOMAIN: process.env.WIKIJUMP_MAIN_DOMAIN,
    WIKIJUMP_FILES_DOMAIN: process.env.WIKIJUMP_FILES_DOMAIN
  }
  t.after(() => {
    for (const [name, value] of Object.entries(previousEnv)) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
  })
  const shapes = [
    {
      label: "canonical-https",
      httpsPort: undefined,
      requestOrigin: "https://scp-wiki.wikijump.localhost"
    },
    {
      label: "stafflab-28443",
      httpsPort: undefined,
      requestOrigin: "https://scp-wiki.wikijump.localhost:28443"
    },
    {
      label: "configured-28443-request-8443",
      httpsPort: "28443",
      requestOrigin: "https://scp-wiki.wikijump.localhost:8443"
    }
  ]
  for (const shape of shapes) {
    process.env.FRAMERAIL_ENV = "local"
    delete process.env.WIKIJUMP_MAIN_DOMAIN
    delete process.env.WIKIJUMP_FILES_DOMAIN
    if (shape.httpsPort === undefined) delete process.env.WIKIJUMP_HTTPS_PORT
    else process.env.WIKIJUMP_HTTPS_PORT = shape.httpsPort
    const { default: options } = await import(
      `../sveltekit-options.ts?csp-header-budget=${shape.label}`
    )
    const directives = options.csp?.directives
    assert.ok(directives, "CSP directives are missing")
    const policy = serializeCspDirectives(directives)
    for (const siteSlug of ["scp-wiki", "scp-jp-sigma10"]) {
      const response = new Response("ok", {
        headers: { "content-security-policy": policy }
      })
      applyStaticSecurityHeaders(
        response,
        "/scp-173",
        siteSlug,
        "local",
        shape.requestOrigin
      )
      const csp = response.headers.get("content-security-policy")
      assert.ok(csp, `${shape.label}/${siteSlug} must materialize a CSP`)
      const cspBytes = Buffer.byteLength(csp)
      assert.ok(
        cspBytes <= 12_288,
        `${shape.label}/${siteSlug} CSP is ${cspBytes} bytes, over the 12288-byte budget`
      )
      assert.equal(response.headers.get("cross-origin-embedder-policy"), "credentialless")
      assert.equal(response.headers.get("x-frame-options"), "DENY")
      assert.doesNotMatch(csp, /\*\.(?:wjfiles|wikijump)\.localhost/u)
      const headers = Object.fromEntries(response.headers.entries())
      const server = createServer((_request, serverResponse) => {
        serverResponse.writeHead(200, headers)
        serverResponse.end("ok")
      })
      await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
      try {
        const address = server.address() as AddressInfo
        assert.equal(typeof address, "object")
        const fetched = await fetch(`http://127.0.0.1:${address.port}/`)
        assert.equal(fetched.status, 200)
        assert.equal(await fetched.text(), "ok")
        assert.equal(fetched.headers.get("content-security-policy"), csp)
        assert.equal(
          fetched.headers.get("cross-origin-embedder-policy"),
          "credentialless"
        )
      } finally {
        server.closeAllConnections()
        await new Promise<void>((resolve) => server.close(() => resolve()))
      }
    }
  }
})
