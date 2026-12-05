import { parse, parseFragment } from "parse5";

import { compareFirstDivergenceTraces } from "./first-divergent-element.mjs";
import {
  DEFAULT_ATTRIBUTE_CHANNELS,
  normalizeAttributeObservation,
  normalizeText,
} from "./render-compare.mjs";

export const ASSEMBLED_PAGE_SET_SCHEMA = "wikijump.assembled_page_set.v1";
export const ASSEMBLED_PAGE_OBSERVATION_SCHEMA = "wikijump.assembled_page_observation.v1";
export const ASSEMBLED_PAGE_BATCH_SCHEMA = "wikijump.assembled_page_observation_batch.v1";
export const ASSEMBLED_PAGE_COMPARE_SCHEMA = "wikijump.assembled_page_compare.v1";

export const PAGE_ROLES = Object.freeze(["front", "article", "hub", "component"]);
export const VOLATILE_KINDS = Object.freeze(["heading_text", "element_id", "class_token"]);
export const REFERENCE_PROVENANCE = Object.freeze(["frozen_capture", "live_readonly"]);
export const SUBJECT_PROVENANCE = Object.freeze(["local", "standing"]);
export const DEFAULT_VISUAL_WIDTHS = Object.freeze([390, 768, 1280]);

export const NOISE_CLASSES = Object.freeze([
  "csp_nonce",
  "csrf_session",
  "timestamp",
  "sync_lag_rows",
  "hostname_map",
  "request_id",
  "cache_buster",
  "random_module_id",
  "page_id",
  "env_id",
]);

const TEXT_CHANNEL_NOISE = Object.freeze([
  ["hostname_map", "hostname_map"],
  ["request_id", "request_id"],
  ["semantic_timestamp", "timestamp"],
  ["cache_buster", "cache_buster"],
  ["env_id", "env_id"],
]);

const BLOCKS = new Set(["p", "div", "blockquote", "li", "dt", "dd", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "td", "th", "pre", "section", "article", "ul", "ol", "table", "header", "footer"]);
const SKIP_TAGS = new Set(["script", "style", "template"]);
const MODULE_CLASS = /^(?:list-pages-box|yui-navset|collapsible-block|footnotes-footer)$/u;
const LIST_CONTAINER_CLASS = /list-pages|listpages/u;
const ROW_CLASS = /^(?:list-pages-item|listpages-item)$/u;

const CHANNEL_NOISE = Object.freeze({
  hostname_map: "hostname_map",
  request_id: "request_id",
  semantic_timestamp: "timestamp",
  cache_buster: "cache_buster",
  env_id: "env_id",
  page_id: "page_id",
  csrf_token: "csrf_session",
  random_module_id: "random_module_id",
});

function textChannels(channels) {
  return {
    hostname_map: channels.hostname_map !== false,
    request_id: channels.request_id !== false,
    semantic_timestamp: channels.semantic_timestamp !== false,
    cache_buster: channels.cache_buster !== false,
    env_id: channels.env_id !== false,
    whitespace_collapse: channels.whitespace_collapse === true,
  };
}

function applyTextChannels(text, channels) {
  const noise = [];
  let current = text;
  for (const [channel, noiseClass] of TEXT_CHANNEL_NOISE) {
    if (!channels[channel]) continue;
    const next = normalizeText(current, {
      hostname_map: false,
      request_id: false,
      semantic_timestamp: false,
      cache_buster: false,
      env_id: false,
      whitespace_collapse: false,
      [channel]: true,
    }).text;
    if (next !== current) noise.push(noiseClass);
    current = next;
  }
  if (channels.whitespace_collapse) {
    current = normalizeText(current, {
      hostname_map: false,
      request_id: false,
      semantic_timestamp: false,
      cache_buster: false,
      env_id: false,
      whitespace_collapse: true,
    }).text;
  }
  return { text: current, noise };
}

function stripCspNonces(text) {
  const next = text.replace(/'nonce-[^']+'/gu, "'nonce-{{csp-nonce}}'");
  return { text: next, changed: next !== text };
}

function finalizeText(parts, channels, noise) {
  let text = parts.join("");
  text = text
    .replace(/[ \t]+\n/gu, "\n")
    .replace(/\n[ \t]+/gu, "\n")
    .replace(/[ \t]{2,}/gu, " ")
    .replace(/\n{2,}/gu, "\n")
    .trim();
  const nonce = stripCspNonces(text);
  if (nonce.changed) noise.add("csp_nonce");
  text = nonce.text;
  const applied = applyTextChannels(text, channels);
  for (const item of applied.noise) noise.add(item);
  return applied.text;
}

function attr(node, name) {
  return node.attrs?.find((attribute) => attribute.name === name)?.value ?? null;
}

function classTokens(node) {
  return (attr(node, "class") ?? "").split(/\s+/u).filter(Boolean);
}

function isSessionName(name) {
  return /(?:^|[-_])(?:session|login|wikidot)[-_]?(?:id|token|key)$/u.test(name);
}

function isSessionField(value) {
  const name = String(value ?? "").toLowerCase();
  return /csrf|xsrf|authenticity/u.test(name) || isSessionName(name);
}

function hasCspNonce(name, value) {
  return name === "nonce" || /(?:^|\s)'nonce-[^']+'/u.test(value);
}

function recordAttributeNoise(node, channels, noise) {
  if (
    channels.csrf_token !== false &&
    (isSessionField(attr(node, "name")) || isSessionField(attr(node, "id")))
  ) {
    noise.add("csrf_session");
  }
  for (const attribute of node.attrs ?? []) {
    const name = attribute.name.toLowerCase();
    const value = attribute.value ?? "";
    if (hasCspNonce(name, value)) {
      noise.add("csp_nonce");
      continue;
    }
    if (channels.csrf_token !== false && isSessionField(name)) {
      noise.add("csrf_session");
      continue;
    }
    const observed = normalizeAttributeObservation({ tag: node.tagName, name, value }, channels);
    if (observed.value !== value) {
      for (const channel of observed.applied) {
        if (CHANNEL_NOISE[channel]) noise.add(CHANNEL_NOISE[channel]);
      }
    }
  }
}

function normalizedAttribute(node, name, channels, noise) {
  const raw = attr(node, name);
  if (raw == null) return null;
  const observed = normalizeAttributeObservation(
    { tag: node.tagName, name, value: raw },
    channels,
  );
  if (observed.value !== raw) {
    for (const channel of observed.applied) {
      if (CHANNEL_NOISE[channel]) noise.add(CHANNEL_NOISE[channel]);
    }
  }
  return observed.value;
}

function shellToken(node, channels, noise) {
  const id = normalizedAttribute(node, "id", channels, noise);
  const classes = [...classTokens(node)].sort();
  let token = node.tagName;
  if (id) token += `#${id}`;
  if (classes.length > 0) token += `.${classes.join(".")}`;
  const src = normalizedAttribute(node, "src", channels, noise);
  const href = normalizedAttribute(node, "href", channels, noise);
  const alt = attr(node, "alt");
  if (alt != null) {
    const normalizedAlt = finalizeText([alt], textChannels(channels), noise);
    token += `[alt=${normalizedAlt}]`;
  }
  if (href != null) token += `[href=${href}]`;
  if (src != null) token += `[src=${src}]`;
  return token;
}

function isFileUrl(value) {
  return (
    /\.(?:png|jpe?g|gif|webp|svg|css|js|pdf|mp3|mp4|ogg|wav|zip)(?:$|[?#])/iu.test(value) ||
    /\/local--files\//u.test(value) ||
    /(?:wdfiles\.com|wjfiles\.(?:com|localhost))/u.test(value)
  );
}

function isModule(node) {
  return classTokens(node).some((token) => MODULE_CLASS.test(token));
}

function isListContainer(node) {
  if (["ul", "ol", "table", "tbody"].includes(node.tagName)) return true;
  return classTokens(node).some((token) => LIST_CONTAINER_CLASS.test(token) && !/item/u.test(token));
}

function isRowElement(node) {
  if (["li", "tr"].includes(node.tagName)) return true;
  return classTokens(node).some((token) => ROW_CLASS.test(token));
}

function collapsedTextMap(root) {
  const map = new Map();
  const visit = (node) => {
    if (node.nodeName === "#text") {
      map.set(node, node.value ?? "");
      return node.value ?? "";
    }
    let combined = "";
    for (const child of node.childNodes ?? []) combined += visit(child);
    map.set(node, combined.replace(/\s+/gu, " ").trim());
    return combined;
  };
  visit(root);
  return map;
}

function containsNode(ancestor, node) {
  let current = node?.parentNode ?? null;
  while (current) {
    if (current === ancestor) return true;
    current = current.parentNode ?? null;
  }
  return false;
}

function followingElements(node) {
  const parent = node.parentNode;
  if (!parent) return [];
  const children = parent.childNodes ?? [];
  const start = children.indexOf(node);
  const result = [];
  for (let index = start + 1; index < children.length; index += 1) {
    if (children[index].tagName) result.push(children[index]);
  }
  return result;
}

function markVolatile(root, regions, textMap) {
  const volatile = new Set();
  const visitElements = (visitor) => {
    const visit = (node) => {
      if (!node.tagName) {
        for (const child of node.childNodes ?? []) visit(child);
        return;
      }
      visitor(node);
      for (const child of node.childNodes ?? []) visit(child);
    };
    visit(root);
  };
  for (const region of regions ?? []) {
    if (region.kind === "element_id") {
      visitElements((node) => {
        if (attr(node, "id") === region.value) volatile.add(node);
      });
    } else if (region.kind === "class_token") {
      visitElements((node) => {
        if (classTokens(node).includes(region.value)) volatile.add(node);
      });
    } else if (region.kind === "heading_text") {
      const matches = [];
      visitElements((node) => {
        if (node.tagName === "html" || node.tagName === "body") return;
        if (textMap.get(node) === region.value) matches.push(node);
      });
      const outermost = matches.filter(
        (node) => !matches.some((other) => other !== node && containsNode(other, node)),
      );
      for (const heading of outermost) {
        const next = followingElements(heading)[0];
        if (!next) continue;
        if (isListContainer(next)) {
          volatile.add(next);
          continue;
        }
        if (!isRowElement(next)) continue;
        for (const sibling of followingElements(heading)) {
          if (!isRowElement(sibling)) break;
          volatile.add(sibling);
        }
      }
    }
  }
  return volatile;
}

function parseHtml(html) {
  if (/<(?:html|head|body)\b/iu.test(html)) return parse(html);
  return parseFragment(html);
}

function createContext(channels, volatile) {
  return {
    channels,
    textChannels: textChannels(channels),
    volatile,
    noise: new Set(),
    skeleton: [],
    textParts: [],
    resources: [],
    modules: [],
    actions: null,
    title: null,
    pageTitle: null,
    recordModules: true,
  };
}

function collectResource(node, ctx) {
  if (node.tagName === "img") {
    ctx.resources.push({
      tag: "img",
      name: "src",
      value: normalizedAttribute(node, "src", ctx.channels, ctx.noise) ?? "",
    });
    const dataSrc = attr(node, "data-src");
    if (dataSrc != null) {
      ctx.resources.push({
        tag: "img",
        name: "data-src",
        value: normalizedAttribute(node, "data-src", ctx.channels, ctx.noise) ?? "",
      });
    }
    return;
  }
  if (node.tagName === "link") {
    const href = attr(node, "href");
    if (href != null) {
      ctx.resources.push({
        tag: "link",
        name: "href",
        value: normalizedAttribute(node, "href", ctx.channels, ctx.noise) ?? "",
      });
    }
    return;
  }
  if (["source", "video", "audio"].includes(node.tagName)) {
    const src = attr(node, "src");
    if (src != null) {
      ctx.resources.push({
        tag: node.tagName,
        name: "src",
        value: normalizedAttribute(node, "src", ctx.channels, ctx.noise) ?? "",
      });
    }
    return;
  }
  if (node.tagName === "a") {
    const href = attr(node, "href");
    if (href != null && isFileUrl(href)) {
      ctx.resources.push({
        tag: "a",
        name: "href",
        value: normalizedAttribute(node, "href", ctx.channels, ctx.noise) ?? "",
      });
    }
  }
}

function subtreeText(node, ctx) {
  if (ctx.volatile.has(node)) return "{{sync-lag-rows}}";
  const nested = createContext(ctx.channels, ctx.volatile);
  nested.noise = ctx.noise;
  nested.recordModules = false;
  walkChildren(node, nested);
  return finalizeText(nested.textParts, ctx.textChannels, ctx.noise);
}

function anchorLabels(node, ctx) {
  const labels = [];
  const visit = (current) => {
    if (!current.tagName) return;
    if (current.tagName === "a") {
      labels.push(subtreeText(current, ctx));
      return;
    }
    for (const child of current.childNodes ?? []) visit(child);
  };
  for (const child of node.childNodes ?? []) visit(child);
  return labels;
}

function hasDescendantId(node, id) {
  for (const child of node.childNodes ?? []) {
    if (!child.tagName) continue;
    if (attr(child, "id") === id || hasDescendantId(child, id)) return true;
  }
  return false;
}

// Sync-lag rows keep the container shell and drop row identity and cardinality; membership moves with import lag and is declared per page.
function emitVolatileRun(elements, ctx) {
  ctx.noise.add("sync_lag_rows");
  const seen = new Set();
  for (const element of elements) {
    recordAttributeNoise(element, ctx.channels, ctx.noise);
    const shell = shellToken(element, ctx.channels, ctx.noise);
    if (seen.has(shell)) continue;
    seen.add(shell);
    ctx.skeleton.push(shell);
    if (isModule(element)) ctx.modules.push({ shell, text: "{{sync-lag-rows}}" });
  }
  ctx.skeleton.push("{{sync-lag-rows}}");
  ctx.textParts.push("\n{{sync-lag-rows}}\n");
}

function walkChildren(node, ctx) {
  const children = node.childNodes ?? [];
  for (let index = 0; index < children.length; index += 1) {
    const child = children[index];
    if (child.tagName && ctx.volatile.has(child)) {
      const run = [child];
      let nextIndex = index + 1;
      while (nextIndex < children.length) {
        const next = children[nextIndex];
        if (next.nodeName === "#text" && /^\s*$/u.test(next.value ?? "")) {
          nextIndex += 1;
          continue;
        }
        if (next.tagName && ctx.volatile.has(next)) {
          run.push(next);
          nextIndex += 1;
          continue;
        }
        break;
      }
      emitVolatileRun(run, ctx);
      index = nextIndex - 1;
      continue;
    }
    walk(child, ctx);
  }
}

function walk(node, ctx) {
  if (node.nodeName === "#text") {
    ctx.textParts.push(node.value ?? "");
    return;
  }
  if (!node.tagName) {
    walkChildren(node, ctx);
    return;
  }
  if (ctx.volatile.has(node)) {
    emitVolatileRun([node], ctx);
    return;
  }
  recordAttributeNoise(node, ctx.channels, ctx.noise);
  const shell = shellToken(node, ctx.channels, ctx.noise);
  ctx.skeleton.push(shell);
  if (node.tagName === "title") {
    ctx.title = subtreeText(node, ctx);
    return;
  }
  if (SKIP_TAGS.has(node.tagName)) return;
  collectResource(node, ctx);
  if (attr(node, "id") === "page-title") ctx.pageTitle = subtreeText(node, ctx);
  if (
    ctx.actions == null &&
    (attr(node, "id") === "page-options-bottom" ||
      (attr(node, "id") === "page-options-container" && !hasDescendantId(node, "page-options-bottom")))
  ) {
    ctx.actions = anchorLabels(node, ctx);
  }
  if (ctx.recordModules && isModule(node)) {
    ctx.modules.push({ shell, text: subtreeText(node, ctx) });
  }
  const block = BLOCKS.has(node.tagName);
  if (block) ctx.textParts.push("\n");
  walkChildren(node, ctx);
  if (block) ctx.textParts.push("\n");
}

export function projectAssembledPage(html, { regions = [], channels = DEFAULT_ATTRIBUTE_CHANNELS } = {}) {
  const activeChannels = { ...DEFAULT_ATTRIBUTE_CHANNELS, ...channels };
  const root = parseHtml(html);
  const textMap = collapsedTextMap(root);
  const volatile = markVolatile(root, regions, textMap);
  const ctx = createContext(activeChannels, volatile);
  walk(root, ctx);
  return {
    title: ctx.title,
    page_title: ctx.pageTitle,
    actions: ctx.actions,
    modules: ctx.modules,
    resources: ctx.resources,
    key_text: finalizeText(ctx.textParts, ctx.textChannels, ctx.noise),
    skeleton: ctx.skeleton,
    noise_classes: [...ctx.noise].sort(),
  };
}

function firstMismatch(left, right) {
  const limit = Math.min(left.length, right.length);
  for (let index = 0; index < limit; index += 1) {
    if (left[index] !== right[index]) return index;
  }
  return left.length === right.length ? -1 : limit;
}

function textWindow(value, offset) {
  const start = Math.max(0, offset - 40);
  return value.slice(start, offset + 40);
}

function finding(check, category, detail, extra = {}, informational = false) {
  return { check, category, detail, informational, ...extra };
}

function diffProjection(reference, subject) {
  const findings = [];
  if (reference.title !== subject.title) {
    findings.push(finding("structural", "title", "document title differs", {
      reference: reference.title,
      subject: subject.title,
    }));
  }
  if (reference.page_title !== subject.page_title) {
    findings.push(finding("structural", "page_title", "page title differs", {
      reference: reference.page_title,
      subject: subject.page_title,
    }));
  }
  const referenceActions = reference.actions ?? [];
  const subjectActions = subject.actions ?? [];
  if (JSON.stringify(referenceActions) !== JSON.stringify(subjectActions)) {
    findings.push(finding("structural", "chrome_actions", "page option actions differ", {
      reference: referenceActions,
      subject: subjectActions,
    }));
  }
  if (JSON.stringify(reference.modules) !== JSON.stringify(subject.modules)) {
    findings.push(finding("structural", "module_output", "module output differs", {
      reference: reference.modules,
      subject: subject.modules,
    }));
  }
  if (JSON.stringify(reference.resources) !== JSON.stringify(subject.resources)) {
    findings.push(finding("structural", "resource_url", "image or file URLs differ", {
      reference: reference.resources,
      subject: subject.resources,
    }));
  }
  if (reference.key_text !== subject.key_text) {
    const offset = firstMismatch([...reference.key_text], [...subject.key_text]);
    findings.push(finding("structural", "key_text", "key text differs after normalization", {
      offset,
      reference: textWindow(reference.key_text, offset),
      subject: textWindow(subject.key_text, offset),
    }));
  }
  const skeletonIndex = firstMismatch(reference.skeleton, subject.skeleton);
  if (skeletonIndex !== -1) {
    findings.push(finding("structural", "dom_structure", "DOM structure differs", {
      index: skeletonIndex,
      reference: reference.skeleton[skeletonIndex] ?? null,
      subject: subject.skeleton[skeletonIndex] ?? null,
      reference_length: reference.skeleton.length,
      subject_length: subject.skeleton.length,
    }));
  }
  return findings;
}

function isAbsoluteHttp(value) {
  try {
    const url = new URL(value);
    return url.protocol === "http:" || url.protocol === "https:";
  } catch {
    return false;
  }
}

function acceptedPaths(page) {
  const paths = new Set(page.paths ?? []);
  if (page.slug === "" || page.slug === "main" || page.role === "front") {
    paths.add("/");
    paths.add("/main");
  }
  if (page.slug) paths.add(`/${page.slug}`);
  return paths;
}

function requestPath(url) {
  const pathname = decodeURIComponent(new URL(url).pathname);
  if (pathname.length > 1 && pathname.endsWith("/")) return pathname.slice(0, -1);
  return pathname || "/";
}

function validateVisual(visual, label) {
  if (visual == null) return [];
  if (typeof visual !== "object" || Array.isArray(visual) || !Array.isArray(visual.widths)) {
    return [`${label} visual.widths must be an array`];
  }
  const seen = new Set();
  const errors = [];
  for (const entry of visual.widths) {
    if (!Number.isInteger(entry?.width) || entry.width <= 0) {
      errors.push(`${label} visual width is invalid`);
      continue;
    }
    if (seen.has(entry.width)) errors.push(`${label} visual width ${entry.width} is duplicated`);
    seen.add(entry.width);
    if (entry.screenshot_sha256 != null && typeof entry.screenshot_sha256 !== "string") {
      errors.push(`${label} screenshot hash must be a string`);
    }
    if (
      entry.layout_trace != null &&
      (typeof entry.layout_trace !== "object" || Array.isArray(entry.layout_trace))
    ) {
      errors.push(`${label} layout trace must be an object`);
    }
  }
  return errors;
}

function validateObservation(observation, role, page) {
  const errors = [];
  const label = role;
  if (observation?.schema !== ASSEMBLED_PAGE_OBSERVATION_SCHEMA) {
    errors.push(`${label} observation schema is unsupported`);
  }
  const allowed = role === "reference" ? REFERENCE_PROVENANCE : SUBJECT_PROVENANCE;
  if (!allowed.includes(observation?.provenance)) {
    errors.push(`${label} provenance must be ${allowed.join(" or ")}`);
  }
  if (observation?.provenance === "frozen_capture" && (typeof observation.evidence_id !== "string" || !observation.evidence_id)) {
    errors.push("frozen_capture requires evidence_id");
  }
  if (observation?.provenance === "live_readonly" && observation.read_only !== true) {
    errors.push("live_readonly requires read_only: true");
  }
  if (observation?.mutated === true) errors.push(`${label} observation is mutated`);
  if ((observation?.provenance === "local" || observation?.provenance === "standing") &&
    (typeof observation.origin !== "string" || !observation.origin)) {
    errors.push(`${label} observation requires origin`);
  }
  if (typeof observation?.html !== "string") errors.push(`${label} html must be a string`);
  if (observation?.page_id !== page.id) errors.push(`${label} page_id does not match ${page.id}`);
  if (observation?.slug !== page.slug) errors.push(`${label} slug does not match ${page.slug}`);
  if (!isAbsoluteHttp(observation?.url)) errors.push(`${label} url must be absolute http(s)`);
  else if (!acceptedPaths(page).has(requestPath(observation.url))) {
    errors.push(`${label} url path is outside the page set`);
  }
  errors.push(...validateVisual(observation?.visual, label));
  return errors;
}

function isFrontPage(page) {
  const paths = new Set(page.paths ?? []);
  return page.slug === "main" || page.slug === "" || paths.has("/") || paths.has("/main");
}

export function representativeCoverageErrors(pageSet) {
  const errors = [];
  if (pageSet?.schema !== ASSEMBLED_PAGE_SET_SCHEMA) errors.push("page set schema is unsupported");
  if (typeof pageSet?.id !== "string" || !pageSet.id) errors.push("page set id is required");
  if (!Array.isArray(pageSet?.pages) || pageSet.pages.length === 0) {
    errors.push("page set has no pages");
    return errors;
  }
  const ids = new Set();
  const roles = new Set();
  let frontOk = false;
  for (const page of pageSet.pages) {
    if (typeof page?.id !== "string" || !page.id) {
      errors.push("page id is required");
      continue;
    }
    if (ids.has(page.id)) errors.push(`duplicate page id: ${page.id}`);
    ids.add(page.id);
    if (!PAGE_ROLES.includes(page.role)) errors.push(`unsupported role: ${page.role}`);
    else roles.add(page.role);
    if (typeof page.slug !== "string") errors.push(`page ${page.id} is missing a slug`);
    if (page.role === "front" && isFrontPage(page)) frontOk = true;
    if (page.paths != null && (!Array.isArray(page.paths) || page.paths.some((path) => typeof path !== "string" || !path.startsWith("/")))) {
      errors.push(`page ${page.id} paths must be absolute`);
    }
    for (const region of page.volatile_regions ?? []) {
      if (!VOLATILE_KINDS.includes(region?.kind) || typeof region?.value !== "string" || !region.value) {
        errors.push(`page ${page.id} has an invalid volatile region`);
      }
    }
    if (page.visual_widths != null && !validWidths(page.visual_widths)) {
      errors.push(`page ${page.id} visual_widths must be positive integers`);
    }
  }
  if (!frontOk) errors.push("page set needs a front page at / or /main");
  for (const role of ["article", "hub", "component"]) {
    if (!roles.has(role)) errors.push(`page set needs a ${role} page`);
  }
  if (pageSet.visual_widths != null && !validWidths(pageSet.visual_widths)) {
    errors.push("visual_widths must be positive integers");
  }
  return errors;
}

function validWidths(widths) {
  return Array.isArray(widths) && widths.every((width) => Number.isInteger(width) && width > 0);
}

function pageInvalid(page, errors) {
  return {
    schema: ASSEMBLED_PAGE_COMPARE_SCHEMA,
    page_id: page?.id ?? null,
    role: page?.role ?? null,
    slug: page?.slug ?? null,
    provenance: null,
    noise_classes: [],
    checks: {
      structural: {
        kind: "structural",
        verdict: "invalid",
        findings: [finding("structural", "invalid_observation", errors.join("; "))],
      },
      visual: { kind: "visual", verdict: "invalid", findings: [] },
    },
    verdict: "invalid",
  };
}

function widthMap(visual) {
  const map = new Map();
  for (const entry of visual?.widths ?? []) map.set(entry.width, entry);
  return map;
}

function compareVisual(reference, subject, widths) {
  const findings = [];
  if (reference.visual == null && subject.visual == null) {
    return {
      kind: "visual",
      verdict: "not_captured",
      findings: [finding("visual", "visual_not_captured", "neither observation includes visual signals", {}, true)],
    };
  }
  if (reference.visual == null || subject.visual == null) {
    findings.push(finding(
      "visual",
      "visual_incomplete",
      reference.visual == null
        ? "reference observation has no visual signals"
        : "subject observation has no visual signals",
      {},
      true,
    ));
  }
  const referenceWidths = widthMap(reference.visual);
  const subjectWidths = widthMap(subject.visual);
  const declared = widths ?? DEFAULT_VISUAL_WIDTHS;
  let compared = 0;
  for (const width of declared) {
    const left = referenceWidths.get(width);
    const right = subjectWidths.get(width);
    if (!left || !right) {
      findings.push(finding("visual", "visual_width_not_captured", `width ${width} is missing from one or both observations`, { width }, true));
      continue;
    }
    const leftShot = typeof left.screenshot_sha256 === "string";
    const rightShot = typeof right.screenshot_sha256 === "string";
    if (leftShot && rightShot) {
      compared += 1;
      if (left.screenshot_sha256 !== right.screenshot_sha256) {
        findings.push(finding("visual", "screenshot_difference", `screenshot hash differs at ${width}px`, {
          width,
          reference: left.screenshot_sha256,
          subject: right.screenshot_sha256,
        }));
      }
    } else if (leftShot || rightShot) {
      findings.push(finding("visual", "visual_incomplete", `screenshot is missing at ${width}px`, { width }, true));
    }
    const leftTrace = left.layout_trace ?? null;
    const rightTrace = right.layout_trace ?? null;
    if (leftTrace && rightTrace) {
      compared += 1;
      const trace = compareFirstDivergenceTraces(rightTrace, leftTrace);
      if (trace.kind !== "none") {
        findings.push(finding("visual", "layout_difference", `layout trace ${trace.kind} at ${width}px`, {
          width,
          trace_kind: trace.kind,
          trace,
        }));
      }
    } else if (leftTrace || rightTrace) {
      findings.push(finding("visual", "visual_incomplete", `layout trace is missing at ${width}px`, { width }, true));
    }
    if (!leftShot && !rightShot && !leftTrace && !rightTrace) {
      findings.push(finding("visual", "visual_width_not_captured", `width ${width} has no screenshot or layout trace`, { width }, true));
    }
  }
  const blocking = findings.some((item) => !item.informational);
  let verdict = "match";
  if (blocking) verdict = "regression";
  else if (compared === 0) verdict = findings.length > 0 ? "incomplete" : "not_captured";
  else if (findings.some((item) => item.informational)) verdict = "incomplete";
  return { kind: "visual", verdict, findings };
}

function regionErrors(page) {
  const errors = [];
  for (const region of page.volatile_regions ?? []) {
    if (!VOLATILE_KINDS.includes(region?.kind) || typeof region?.value !== "string" || !region.value) {
      errors.push(`page ${page.id} has an invalid volatile region`);
    }
  }
  return errors;
}

export function compareAssembledPage({
  page,
  reference,
  subject,
  channels = DEFAULT_ATTRIBUTE_CHANNELS,
  visualWidths = null,
} = {}) {
  const errors = [
    ...regionErrors(page ?? {}),
    ...validateObservation(reference, "reference", page ?? {}),
    ...validateObservation(subject, "subject", page ?? {}),
  ];
  if (errors.length > 0) return pageInvalid(page, errors);
  const findings = [];
  if (reference.url === subject.url) {
    findings.push(finding("structural", "self_comparison", `identical URLs: ${reference.url}`));
  }
  const activeChannels = { ...DEFAULT_ATTRIBUTE_CHANNELS, ...channels };
  const referenceProjection = projectAssembledPage(reference.html, {
    regions: page.volatile_regions ?? [],
    channels: activeChannels,
  });
  const subjectProjection = projectAssembledPage(subject.html, {
    regions: page.volatile_regions ?? [],
    channels: activeChannels,
  });
  findings.push(...diffProjection(referenceProjection, subjectProjection));
  const noise = [...new Set([...referenceProjection.noise_classes, ...subjectProjection.noise_classes])].sort();
  if (noise.length > 0) {
    findings.push(finding("structural", "normalized_noise", `normalized noise classes: ${noise.join(", ")}`, {
      noise_classes: noise,
    }, true));
  }
  const structuralBlocking = findings.some((item) => item.check === "structural" && !item.informational);
  const visual = compareVisual(
    reference,
    subject,
    visualWidths ?? page.visual_widths ?? DEFAULT_VISUAL_WIDTHS,
  );
  const verdict = structuralBlocking || visual.verdict === "regression" ? "regression" : "match";
  return {
    schema: ASSEMBLED_PAGE_COMPARE_SCHEMA,
    page_id: page.id,
    role: page.role,
    slug: page.slug,
    provenance: {
      reference: reference.provenance,
      subject: subject.provenance,
      reference_evidence_id: reference.evidence_id ?? null,
      subject_origin: subject.origin ?? null,
    },
    noise_classes: noise,
    checks: {
      structural: {
        kind: "structural",
        verdict: structuralBlocking ? "regression" : "match",
        findings: findings.filter((item) => item.check === "structural"),
      },
      visual,
    },
    verdict,
  };
}

function countVerdicts(pages, kind) {
  const counts = {};
  for (const page of pages) {
    const verdict = page.checks?.[kind]?.verdict ?? page.verdict;
    counts[verdict] = (counts[verdict] ?? 0) + 1;
  }
  return counts;
}

export function compareAssembledSet({ pageSet, batch, runId, channels } = {}) {
  const coverage = representativeCoverageErrors(pageSet);
  if (batch?.schema !== ASSEMBLED_PAGE_BATCH_SCHEMA || !Array.isArray(batch?.pages)) {
    coverage.push("observation batch schema is unsupported");
  }
  if (coverage.length > 0) {
    return {
      schema: ASSEMBLED_PAGE_COMPARE_SCHEMA,
      run_id: runId ?? null,
      page_set_id: pageSet?.id ?? null,
      noise_catalog: NOISE_CLASSES,
      noise_classes: [],
      verdict: "invalid",
      pages: [],
      findings: [finding("structural", "page_set_invalid", coverage.join("; "))],
      aggregate: { pages_total: 0, regressions: [] },
    };
  }
  const known = new Set(pageSet.pages.map((page) => page.id));
  const pages = [];
  for (const page of pageSet.pages) {
    const entry = batch.pages.find((candidate) => candidate?.page_id === page.id);
    if (!entry) {
      pages.push({
        schema: ASSEMBLED_PAGE_COMPARE_SCHEMA,
        page_id: page.id,
        role: page.role,
        slug: page.slug,
        provenance: null,
        noise_classes: [],
        checks: {
          structural: {
            kind: "structural",
            verdict: "regression",
            findings: [finding("structural", "page_not_observed", `no observation for ${page.id}`)],
          },
          visual: {
            kind: "visual",
            verdict: "not_captured",
            findings: [finding("visual", "visual_not_captured", "page was not observed", {}, true)],
          },
        },
        verdict: "regression",
      });
      continue;
    }
    pages.push(compareAssembledPage({
      page,
      reference: entry.reference,
      subject: entry.subject,
      channels,
      visualWidths: page.visual_widths ?? pageSet.visual_widths ?? DEFAULT_VISUAL_WIDTHS,
    }));
  }
  for (const entry of batch.pages) {
    if (!known.has(entry?.page_id)) {
      pages.push(pageInvalid({ id: entry?.page_id ?? null }, [`unknown page_id: ${entry?.page_id ?? ""}`]));
    }
  }
  const noise = [...new Set(pages.flatMap((page) => page.noise_classes ?? []))].sort();
  let verdict = "match";
  if (pages.some((page) => page.verdict === "invalid")) verdict = "invalid";
  else if (pages.some((page) => page.verdict === "regression")) verdict = "regression";
  return {
    schema: ASSEMBLED_PAGE_COMPARE_SCHEMA,
    run_id: runId ?? null,
    page_set_id: pageSet.id,
    noise_catalog: NOISE_CLASSES,
    noise_classes: noise,
    verdict,
    pages,
    aggregate: {
      pages_total: pages.length,
      structural: countVerdicts(pages, "structural"),
      visual: countVerdicts(pages, "visual"),
      regressions: pages.filter((page) => page.verdict === "regression").map((page) => page.page_id),
    },
  };
}
