
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

import {codePointCompare, sha256Hex, stableStringify} from "./canonical-json.mjs";

export const CORPUS_CAPTURE_EXPORT_PROFILE = "wikijump-import-capture";
export const BRANCH_SITES = Object.freeze({
  cn: "scp-wiki-cn", cs: "scp-cs", de: "scp-wiki-de", en: "scp-wiki",
  es: "lafundacionscp", fr: "fondationscp", id: "scp-id", int: "scp-int",
  it: "fondazionescp", jp: "scp-jp", ko: "scpko", pl: "scp-pl",
  "pt-br": "scp-pt-br", th: "scp-th", ua: "scp-ukrainian", vn: "scp-vn",
  "zh-tr": "scp-zh-tr", "05command": "05command", translate: "translate", www: "www",
});
export const CORPUS_CAPTURE_EXPORT_TRANSPORTS = Object.freeze([
  "xmlrpc",
  "wikidot.py-fallback",
  "owner-ledger",
  "stored-capture",
]);

const CAPABILITY_QUERY_KEYS = new Set([
  "access_token",
  "auth",
  "authorization",
  "key",
  "session",
  "token",
  "ukey",
]);

function isPlainObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function canonicalizeCaptureValue(value, keyPath = "payload", redactions = []) {
  if (Array.isArray(value)) {
    return value.map((item, index) =>
      canonicalizeCaptureValue(item, `${keyPath}[${index}]`, redactions),
    );
  }
  if (isPlainObject(value)) {
    const result = {};
    for (const [key, rawValue] of Object.entries(value)) {
      const childPath = keyPath === "" ? key : `${keyPath}.${key}`;
      if ((key === "download_url" || key === "url") && typeof rawValue === "string") {
        const {redacted, reason} = redactCapabilityUrl(rawValue);
        if (reason !== null) redactions.push({path: childPath, reason});
        result[key] = redacted;
      } else {
        result[key] = canonicalizeCaptureValue(rawValue, childPath, redactions);
      }
    }
    return result;
  }
  return value;
}

function redactCapabilityUrl(url) {
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    return {redacted: url, reason: null};
  }
  const kept = [];
  let removed = false;
  for (const [key, value] of parsed.searchParams.entries()) {
    if (CAPABILITY_QUERY_KEYS.has(key.toLowerCase())) {
      removed = true;
    } else {
      kept.push([key, value]);
    }
  }
  if (!removed && parsed.hash === "") return {redacted: url, reason: null};
  parsed.search = "";
  for (const [key, value] of kept) parsed.searchParams.append(key, value);
  parsed.hash = "";
  return {redacted: parsed.toString(), reason: "capability_token_redacted"};
}

export function canonicalCorpusJsonBytes(value) {
  return Buffer.from(`${stableStringify(value)}\n`, "utf8");
}

// Python json.dumps(value, indent=2, ensure_ascii=False, sort_keys=True).
function stableStringifyPretty(value, level = 0) {
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  const pad = "  ".repeat(level + 1);
  const closePad = "  ".repeat(level);
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    const items = value.map((item) => `${pad}${stableStringifyPretty(item, level + 1)}`);
    return `[\n${items.join(",\n")}\n${closePad}]`;
  }
  const keys = Object.keys(value).sort(codePointCompare);
  if (keys.length === 0) return "{}";
  const items = keys.map(
    (key) => `${pad}${JSON.stringify(key)}: ${stableStringifyPretty(value[key], level + 1)}`,
  );
  return `{\n${items.join(",\n")}\n${closePad}}`;
}

export function prettyCorpusJsonBytes(value) {
  return Buffer.from(`${stableStringifyPretty(value)}\n`, "utf8");
}

// Python json.dumps(value, ensure_ascii=False, sort_keys=True) with the
// default separators (", ", ": ") — the observations.ndjson line form.
function spacedStringify(value) {
  if (value === null || typeof value !== "object") return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map((item) => spacedStringify(item)).join(", ")}]`;
  const keys = Object.keys(value).sort(codePointCompare);
  return `{${keys
    .map((key) => `${JSON.stringify(key)}: ${spacedStringify(value[key])}`)
    .join(", ")}}`;
}

export function observationLineBytes(record) {
  return Buffer.from(`${spacedStringify(record)}\n`, "utf8");
}

function atomicWriteBytes(filePath, bytes) {
  fs.mkdirSync(path.dirname(filePath), {recursive: true});
  const temporary = `${filePath}.tmp-${process.pid}-${crypto.randomBytes(4).toString("hex")}`;
  fs.writeFileSync(temporary, bytes);
  fs.renameSync(temporary, filePath);
}

function writeImmutableBytes(filePath, bytes, label) {
  if (fs.existsSync(filePath)) {
    if (!fs.readFileSync(filePath).equals(bytes)) {
      throw new Error(`${label}: immutable file exists with different bytes: ${filePath}`);
    }
    return false;
  }
  atomicWriteBytes(filePath, bytes);
  return true;
}

function snapshotContentBinding(snapshot) {
  if (!isPlainObject(snapshot)) return snapshot;
  const {run_id: _runId, observed_at: _observedAt, ...rest} = snapshot;
  const stripResponseReceivedAt = (reference) => {
    if (!isPlainObject(reference)) return reference;
    const {received_at: _receivedAt, ...kept} = reference;
    return kept;
  };
  return {
    ...rest,
    get_meta_response: stripResponseReceivedAt(rest.get_meta_response),
    get_one_response: stripResponseReceivedAt(rest.get_one_response),
  };
}

function writeSnapshotBytes(filePath, bytes, label) {
  if (fs.existsSync(filePath)) {
    const existing = readJsonIfExists(filePath);
    const incoming = JSON.parse(bytes.toString("utf8"));
    if (
      stableStringify(snapshotContentBinding(existing)) !==
      stableStringify(snapshotContentBinding(incoming))
    ) {
      throw new Error(`${label}: immutable file exists with different bytes: ${filePath}`);
    }
    return false;
  }
  atomicWriteBytes(filePath, bytes);
  return true;
}

export function assertSafePageFullname(fullname) {
  if (
    typeof fullname !== "string" ||
    fullname.length === 0 ||
    fullname === "." ||
    fullname === ".." ||
    fullname.includes("/") ||
    fullname.includes("\\") ||
    fullname.includes("\0")
  ) {
    throw new Error(`page fullname is unsafe: ${String(fullname)}`);
  }
}

function assertSafeBranch(branch) {
  if (
    typeof branch !== "string" ||
    branch.length === 0 ||
    branch === "." ||
    branch === ".." ||
    branch.includes("/") ||
    branch.includes("\\") ||
    branch.includes("\0")
  ) {
    throw new Error("corpus branch must be one safe path component");
  }
}

const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function validateOwnerEntityId(value, label = "owner_entity_id") {
  if (typeof value !== "string" || !UUID_PATTERN.test(value.trim())) {
    throw new Error(`invalid ${label}: ${String(value)}`);
  }
  return value.trim().toLowerCase();
}

function normalizeLifecycleEvent(event, expectedBranch) {
  if (!isPlainObject(event)) throw new Error("lifecycle event is not a JSON object");
  const {event_type: eventType, branch, entity_id: rawEntityId, old_slug: oldSlug,
    new_slug: newSlug, match_method: matchMethod, observed_at: observedAt,
    run_id: rawRunId} = event;
  if (eventType !== "rename" && eventType !== "tombstone") {
    throw new Error(`invalid lifecycle event_type: ${String(eventType)}`);
  }
  if (typeof branch !== "string" || branch.length === 0) {
    throw new Error("lifecycle event has no branch");
  }
  if (expectedBranch !== undefined && branch !== expectedBranch) {
    throw new Error(`lifecycle event branch mismatch: ${branch} != ${expectedBranch}`);
  }
  assertSafePageFullname(oldSlug);
  if (eventType === "rename") assertSafePageFullname(newSlug);
  else if (newSlug !== null) throw new Error("tombstone lifecycle event must have new_slug null");
  if (typeof matchMethod !== "string" || matchMethod.trim().length === 0) {
    throw new Error("lifecycle event has no match_method");
  }
  if (typeof observedAt !== "string" || Number.isNaN(Date.parse(observedAt))) {
    throw new Error(`invalid lifecycle event observed_at: ${String(observedAt)}`);
  }
  const utcObservedAt = observedAt.endsWith("Z") || observedAt.endsWith("+00:00")
    ? observedAt
    : new Date(observedAt).toISOString();
  const normalized = {
    event_type: eventType,
    branch,
    entity_id: validateOwnerEntityId(rawEntityId, "lifecycle event entity_id"),
    old_slug: oldSlug,
    new_slug: newSlug,
    match_method: matchMethod.trim(),
    observed_at: utcObservedAt,
  };
  if (rawRunId !== undefined && rawRunId !== null) {
    if (typeof rawRunId !== "string" || !rawRunId.trim() || rawRunId.includes("/") || rawRunId.includes("\\")) {
      throw new Error(`invalid lifecycle event run_id: ${String(rawRunId)}`);
    }
    normalized.run_id = rawRunId.trim();
  }
  return normalized;
}

function orderLifecycleEvents(events) {
  const eventTime = (event) => parseUtcMillis(event.observed_at) ?? Number.POSITIVE_INFINITY;
  const chronological = [...events].sort((a, b) => eventTime(a) - eventTime(b));
  const ordered = [];
  let position = 0;
  while (position < chronological.length) {
    const groupTime = eventTime(chronological[position]);
    const pending = [];
    while (position < chronological.length && eventTime(chronological[position]) === groupTime) {
      pending.push(chronological[position]);
      position += 1;
    }
    while (pending.length > 0) {
      let progressed = false;
      for (let i = 0; i < pending.length; i += 1) {
        const candidate = pending[i];
        const hasPredecessor = pending.some(
          (other, index) =>
            index !== i &&
            other.entity_id === candidate.entity_id &&
            other.event_type === "rename" &&
            other.new_slug === candidate.old_slug &&
            !(candidate.event_type === "rename" && candidate.new_slug === other.old_slug),
        );
        if (!hasPredecessor) {
          ordered.push(candidate);
          pending.splice(i, 1);
          progressed = true;
          break;
        }
      }
      if (!progressed) ordered.push(...pending.splice(0, pending.length));
    }
  }
  return ordered;
}

export function collectLifecycleEvents(captures, explicitEvents = null) {
  const rawEvents = [
    ...(Array.isArray(explicitEvents) ? explicitEvents : []),
    ...captures.flatMap((capture) =>
      Array.isArray(capture?.lifecycle_events) ? capture.lifecycle_events : [],
    ),
  ];
  const byKey = new Map();
  for (const event of rawEvents) {
    const normalized = normalizeLifecycleEvent(event);
    byKey.set(stableStringify(normalized), normalized);
  }
  return orderLifecycleEvents([...byKey.values()]);
}

function lifecycleEventIdentity(event) {
  const {run_id: _runId, ...identity} = event;
  return stableStringify(identity);
}

function parseUtcMillis(value) {
  if (typeof value !== "string" || !value.trim()) return null;
  let text = value.trim();
  if (/[zZ]$/.test(text)) text = `${text.slice(0, -1)}+00:00`;
  if (!/[+-]\d{2}:?\d{2}$/.test(text)) text = `${text}+00:00`;
  const parsed = Date.parse(text);
  return Number.isFinite(parsed) ? parsed : null;
}

function perSlugCaptureTimes(branchRoot, entityId, slug) {
  const times = [];
  const observationPath = path.join(branchRoot, "by-uuid", entityId, "observations.ndjson");
  if (fs.existsSync(observationPath)) {
    for (const line of fs.readFileSync(observationPath, "utf8").split("\n")) {
      if (!line.trim()) continue;
      const observation = JSON.parse(line);
      if (observation?.fullname === slug) {
        const at = parseUtcMillis(observation.observed_at);
        if (at !== null) times.push(at);
      }
    }
  }
  const snapshotsDir = path.join(branchRoot, "by-uuid", entityId, "snapshots");
  if (fs.existsSync(snapshotsDir)) {
    for (const entry of fs.readdirSync(snapshotsDir, {withFileTypes: true})) {
      if (!entry.isFile() || !entry.name.endsWith(".json")) continue;
      const snapshot = readJsonIfExists(path.join(snapshotsDir, entry.name));
      if (snapshot?.fullname === slug) {
        const at = parseUtcMillis(snapshot.observed_at);
        if (at !== null) times.push(at);
      }
    }
  }
  return times;
}

function eventTimeBetween(event, low, high) {
  const at = parseUtcMillis(event.observed_at);
  return at !== null && at > low && at < high;
}

function terminalRetiredPairs(events) {
  const retired = new Set();
  for (const event of events) {
    retired.add(`${event.entity_id}\0${event.old_slug}`);
    if (event.event_type === "rename") {
      retired.delete(`${event.entity_id}\0${event.new_slug}`);
    }
  }
  return retired;
}

export function readProjectionRetirements(branchRoot, expectedBranch = undefined, extraEvents = []) {
  const retired = new Set();
  const latestArrivalAt = new Map();
  const lifecyclePath = path.join(branchRoot, "lifecycle-events.json");
  let historyEvents = [];
  if (fs.existsSync(lifecyclePath)) {
    const parsed = JSON.parse(fs.readFileSync(lifecyclePath, "utf8"));
    if (!isPlainObject(parsed) || !Array.isArray(parsed.events)) {
      throw new Error(`${lifecyclePath}: lifecycle events has no events list`);
    }
    if (expectedBranch !== undefined && parsed.branch !== expectedBranch) {
      throw new Error(
        `lifecycle events branch mismatch: ${parsed.branch} != ${expectedBranch}`,
      );
    }
    historyEvents = parsed.events.map(
      (rawEvent) => normalizeLifecycleEvent(rawEvent, expectedBranch ?? parsed.branch),
    );
  }
  const byKey = new Map();
  for (const event of [...historyEvents, ...extraEvents]) {
    const key = lifecycleEventIdentity(event);
    if (!byKey.has(key)) byKey.set(key, event);
  }
  const orderedEvents = orderLifecycleEvents([...byKey.values()]);
  for (const event of orderedEvents) {
    retired.add(`${event.entity_id}\0${event.old_slug}`);
    if (event.event_type === "rename") {
      const key = `${event.entity_id}\0${event.new_slug}`;
      retired.delete(key);
      const arrivalAt = parseUtcMillis(event.observed_at);
      if (arrivalAt !== null && (!latestArrivalAt.has(key) || arrivalAt > latestArrivalAt.get(key))) {
        latestArrivalAt.set(key, arrivalAt);
      }
    }
  }
  const eventRetired = terminalRetiredPairs(orderLifecycleEvents(historyEvents));
  const combinedRetired = new Set(retired);
  const pagesDir = path.join(branchRoot, "pages");
  if (fs.existsSync(pagesDir)) {
    for (const entry of fs.readdirSync(pagesDir, {withFileTypes: true})) {
      if (!entry.isDirectory()) continue;
      const slug = entry.name;
      const current = readJsonIfExists(path.join(pagesDir, slug, "current.json"));
      const fileOwner = readEntityIdFile(branchRoot, slug);
      if (current === null) continue;
      const currentOwner = current.entity_id === undefined
        ? null
        : validateOwnerEntityId(current.entity_id, "current.json entity_id");
      if (currentOwner !== null && fileOwner !== null && fileOwner !== currentOwner) {
        throw new Error(
          `inconsistent current.json and entity_id.txt for ${slug}: ${currentOwner} != ${fileOwner}`,
        );
      }
      const owner = currentOwner ?? fileOwner;
      if (owner === null) continue;
      const key = `${owner}\0${slug}`;
      if (isRetiredProjection(current)) {
        const markerAt = parseUtcMillis(
          current.renamed_at || current.tombstoned_at || current.deleted_at
          || current.observed_at || current.updated_at,
        );
        const arrivalAt = latestArrivalAt.get(key);
        if (
          !combinedRetired.has(key) &&
          markerAt !== null &&
          arrivalAt !== undefined &&
          arrivalAt > markerAt
        ) {
          retired.delete(key);
        } else {
          retired.add(key);
        }
      } else if (eventRetired.has(key)) {
        throw new Error(`active projection conflicts with retired lifecycle for ${owner} at ${slug}`);
      } else {
        retired.delete(key);
      }
    }
  }
  return retired;
}

export function rawCapturePayloadProblem(payload, options = {}) {
  const allowEmptyHtml = options?.allowEmptyHtml === true;
  if (!isPlainObject(payload)) return "payload is not a JSON object";
  try {
    assertSafePageFullname(payload.fullname);
  } catch {
    return "payload fullname is missing or unsafe";
  }
  if (typeof payload.content !== "string") {
    return "payload has no string content field (not a raw capture)";
  }
  if (typeof payload.html !== "string") {
    return "payload has no string html field (not a raw capture)";
  }
  if (!allowEmptyHtml && payload.html.trim().length === 0) {
    return "payload html is empty or whitespace-only";
  }
  if (
    !allowEmptyHtml &&
    (typeof payload.html_capture_method !== "string" ||
      payload.html_capture_method.trim().length === 0)
  ) {
    return "payload html_capture_method is not a non-empty string";
  }
  if (typeof payload.title !== "string") return "payload title is not a string";
  if (typeof payload.created_at !== "string" || payload.created_at.length === 0) {
    return "payload created_at is not a non-empty string";
  }
  if (typeof payload.updated_at !== "string" || payload.updated_at.length === 0) {
    return "payload updated_at is not a non-empty string";
  }
  return null;
}

export function deriveMetaProjection(canonicalPayload) {
  const meta = {};
  for (const [key, value] of Object.entries(canonicalPayload)) {
    if (key !== "content" && key !== "html" && key !== "html_capture_method") meta[key] = value;
  }
  if (!Object.hasOwn(meta, "parent_title")) meta.parent_title = null;
  if (!Object.hasOwn(meta, "title_shown")) meta.title_shown = null;
  return meta;
}

function emptyIndex() {
  return {schema_version: 1, entities: {}, by_site_created_at: {}, pending_ambiguities: []};
}

function loadIndex(branchRoot) {
  const indexPath = path.join(branchRoot, "index.json");
  if (!fs.existsSync(indexPath)) return emptyIndex();
  const parsed = JSON.parse(fs.readFileSync(indexPath, "utf8"));
  if (!isPlainObject(parsed) || !isPlainObject(parsed.entities)) {
    throw new Error(`${indexPath}: corpus index has no entities object`);
  }
  return {
    schema_version: 1,
    entities: parsed.entities,
    by_site_created_at: isPlainObject(parsed.by_site_created_at)
      ? parsed.by_site_created_at
      : {},
    pending_ambiguities: Array.isArray(parsed.pending_ambiguities)
      ? parsed.pending_ambiguities
      : [],
  };
}

function readEntityIdFile(branchRoot, fullname) {
  const entityPath = path.join(branchRoot, "pages", fullname, "entity_id.txt");
  if (!fs.existsSync(entityPath)) return null;
  const text = fs.readFileSync(entityPath, "utf8").trim();
  return text.length > 0 ? text : null;
}

function resolveEntityId({
  branchRoot,
  identityBranchRoot,
  site,
  fullname,
  ownerEntityId = null,
  lifecycleEvents = [],
}) {
  let existing = null;
  for (const root of [branchRoot, identityBranchRoot]) {
    if (root === null || root === undefined) continue;
    const fromFile = readEntityIdFile(root, fullname);
    if (fromFile !== null) {
      existing = fromFile;
      break;
    }
  }
  if (existing === null) {
    for (const root of [branchRoot, identityBranchRoot]) {
      if (root === null || root === undefined) continue;
      const indexPath = path.join(root, "index.json");
      if (!fs.existsSync(indexPath)) continue;
      const parsed = JSON.parse(fs.readFileSync(indexPath, "utf8"));
      for (const entity of Object.values(parsed.entities ?? {})) {
        if (entity?.site === site && entity?.current_fullname === fullname) {
          existing = entity.entity_id;
          break;
        }
      }
      if (existing !== null) break;
    }
  }
  if (ownerEntityId !== null) {
    if (existing !== null && existing !== ownerEntityId) {
      const terminalRetired = terminalRetiredPairs(lifecycleEvents);
      const retiredPriorOwner = terminalRetired.has(`${existing}\0${fullname}`);
      if (!retiredPriorOwner) {
        throw new Error(
          `owner_entity_id conflict for ${fullname}: ${ownerEntityId} != ${existing}`,
        );
      }
    }
    return ownerEntityId;
  }
  return existing;
}

function updateEntityFreshness(entity, {observedAt, runId}) {
  const existing = Date.parse(entity.last_status_confirmed_at ?? "");
  const incoming = parseUtcMillis(observedAt);
  if (Number.isFinite(existing) && incoming !== null && incoming <= existing) return;
  entity.last_observed_at = observedAt;
  entity.last_checked_run_id = runId;
  entity.last_status_confirmed_at = observedAt;
}

function pushUnique(list, value) {
  if (typeof value === "string" && value.length > 0 && !list.includes(value)) {
    list.push(value);
  }
}

const ENTITY_FIELDS = new Set([
  "entity_id", "site", "entity_type", "created_at", "first_seen_at",
  "last_observed_at", "last_checked_run_id", "last_status_confirmed_at",
  "current_fullname", "current_title", "status", "aliases",
  "latest_content_sha256", "latest_updated_at", "latest_page_revision",
  "latest_tags", "flags",
]);

// Mirrors the Entity dataclass in scp_wiki_wikidot/models.py; IdentityIndex
// constructs Entity(**record) and rejects any other keyword.
function sanitizeIndexEntity(entity, {site, runId, observedAt, fullname = "", createdAt = null}) {
  const clean = {};
  for (const [key, value] of Object.entries(entity)) {
    if (ENTITY_FIELDS.has(key)) clean[key] = value;
  }
  clean.entity_id ??= entity.entity_id;
  clean.site ??= site;
  clean.entity_type = "page";
  clean.created_at ??= createdAt ?? observedAt;
  clean.first_seen_at ??= observedAt;
  clean.last_observed_at ??= observedAt;
  clean.last_checked_run_id ??= runId;
  clean.last_status_confirmed_at ??= observedAt;
  clean.current_fullname ??= fullname;
  clean.current_title ??= "";
  clean.status ??= "active";
  clean.aliases ??= {fullnames: [], titles: [], created_by_values: []};
  clean.flags ??= [];
  return clean;
}

function upsertIndexEntity(index, {entityId, site, meta, contentSha256, observedAt, runId}) {
  const existing = isPlainObject(index.entities[entityId])
    ? sanitizeIndexEntity(index.entities[entityId], {site, runId, observedAt, fullname: meta.fullname, createdAt: meta.created_at})
    : null;
  const entity = existing ?? {
    entity_id: entityId,
    site,
    entity_type: "page",
    created_at: meta.created_at,
    first_seen_at: observedAt,
    aliases: {fullnames: [], titles: [], created_by_values: []},
    flags: [],
  };
  entity.aliases ??= {fullnames: [], titles: [], created_by_values: []};
  entity.aliases.fullnames ??= [];
  entity.aliases.titles ??= [];
  entity.aliases.created_by_values ??= [];
  pushUnique(entity.aliases.fullnames, meta.fullname);
  pushUnique(entity.aliases.titles, meta.title);
  pushUnique(entity.aliases.created_by_values, meta.created_by);
  entity.current_fullname = meta.fullname;
  entity.current_title = meta.title;
  entity.status = "active";
  entity.last_observed_at = observedAt;
  entity.last_checked_run_id = runId;
  entity.last_status_confirmed_at = observedAt;
  entity.latest_content_sha256 = contentSha256;
  entity.latest_updated_at = meta.updated_at;
  entity.latest_page_revision = Number.isInteger(meta.revisions) ? meta.revisions : null;
  entity.latest_tags = Array.isArray(meta.tags) ? [...meta.tags] : [];
  index.entities[entityId] = entity;
  const key = `${site}|${meta.created_at}`;
  const bucket = (index.by_site_created_at[key] ??= []);
  if (!bucket.includes(entityId)) bucket.push(entityId);
  return entity;
}

function indexEntityForEvent(index, event, allowAdoption, {site, runId, knownEntities = new Set()}) {
  if (isPlainObject(index.entities[event.entity_id])) {
    const entity = sanitizeIndexEntity(index.entities[event.entity_id], {
      site, runId, observedAt: event.observed_at, fullname: event.old_slug,
    });
    index.entities[event.entity_id] = entity;
    return {entityId: event.entity_id, entity};
  }
  if (!allowAdoption) return {entityId: event.entity_id, entity: null};
  for (const [entityId, rawEntity] of Object.entries(index.entities)) {
    if (
      entityId !== event.entity_id &&
      (knownEntities.has(entityId) ||
        (isPlainObject(rawEntity) && rawEntity.last_checked_run_id !== undefined))
    ) {
      continue;
    }
    if (
      isPlainObject(rawEntity) &&
      (rawEntity.current_fullname === event.old_slug ||
        (Array.isArray(rawEntity.aliases?.fullnames) &&
          rawEntity.aliases.fullnames.includes(event.old_slug)))
    ) {
      delete index.entities[entityId];
      const entity = sanitizeIndexEntity(
        {...rawEntity, entity_id: event.entity_id},
        {site, runId, observedAt: event.observed_at, fullname: event.old_slug},
      );
      index.entities[event.entity_id] = entity;
      for (const bucket of Object.values(index.by_site_created_at)) {
        if (Array.isArray(bucket)) {
          for (let i = 0; i < bucket.length; i += 1) {
            if (bucket[i] === entityId) bucket[i] = event.entity_id;
          }
        }
      }
      return {entityId: event.entity_id, entity};
    }
  }
  return {entityId: event.entity_id, entity: null};
}

function validateOccupancyTimeline({branchRoot, index, knownEvents, newEvents, activeCaptureOwners}) {
  const storedOwners = new Map();
  const liveOwners = new Map();
  const addToOwners = (map, slug, owner) => {
    if (!map.has(slug)) map.set(slug, new Set());
    map.get(slug).add(owner);
  };
  const addLiveOwner = (slug, owner) => {
    if (!liveOwners.has(slug)) liveOwners.set(slug, new Set());
    const owners = liveOwners.get(slug);
    if (!owners.has(owner) && owners.size > 0) {
      throw new Error(
        `contradictory live ownership for ${slug}: `
        + `${[...owners].join(", ")} and ${owner} are both active`,
      );
    }
    owners.add(owner);
    addToOwners(storedOwners, slug, owner);
  };
  for (const entity of Object.values(index.entities)) {
    if (
      isPlainObject(entity) &&
      entity.status === "active" &&
      typeof entity.current_fullname === "string"
    ) {
      addLiveOwner(entity.current_fullname, validateOwnerEntityId(entity.entity_id));
    }
  }
  for (const entry of fs.readdirSync(path.join(branchRoot, "pages"), {withFileTypes: true})) {
    if (!entry.isDirectory()) continue;
    const slug = entry.name;
    const current = readJsonIfExists(path.join(branchRoot, "pages", slug, "current.json"));
    if (isPlainObject(current) && (!current.status || current.status === "active")) {
      addLiveOwner(slug, validateOwnerEntityId(current.entity_id, "current.json entity_id"));
    } else if (current === null) {
      const fileOwner = readEntityIdFile(branchRoot, slug);
      if (fileOwner !== null) addLiveOwner(slug, fileOwner);
    }
  }
  for (const [slug, owner] of activeCaptureOwners) addToOwners(storedOwners, slug, owner);

  const arrivals = new Map();
  const addToMap = (map, slug, owner) => {
    if (!map.has(slug)) map.set(slug, new Set());
    map.get(slug).add(owner);
  };
  const firstEventByPair = new Map();
  for (const event of knownEvents) {
    if (event.event_type === "rename") {
      addToMap(arrivals, event.new_slug, event.entity_id);
    }
    const fromKey = `${event.entity_id}\0${event.old_slug}`;
    if (!firstEventByPair.has(fromKey)) firstEventByPair.set(fromKey, event);
    if (event.event_type === "rename") {
      const toKey = `${event.entity_id}\0${event.new_slug}`;
      if (!firstEventByPair.has(toKey)) firstEventByPair.set(toKey, event);
    }
  }
  const orderedKnown = orderLifecycleEvents(knownEvents);
  const captureEvidenceFor = (owner, slug, afterTime, beforeTime) =>
    perSlugCaptureTimes(branchRoot, owner, slug).some(
      (at) => at > afterTime && at < beforeTime,
    );
  const departureClaims = [];
  for (const [key, firstEvent] of firstEventByPair) {
    if (firstEvent.old_slug === null || firstEvent.old_slug === undefined) continue;
    const [owner, slug] = key.split("\0");
    if (firstEvent.entity_id !== owner || firstEvent.old_slug !== slug) continue;
    departureClaims.push({owner, slug, event: firstEvent, time: parseUtcMillis(firstEvent.observed_at)});
  }
  departureClaims.sort((a, b) => (a.time ?? Number.POSITIVE_INFINITY) - (b.time ?? Number.POSITIVE_INFINITY));
  const occupant = new Map();
  for (const claim of departureClaims) {
    const earlierDeparture = departureClaims.find(
      (other) =>
        other.slug === claim.slug &&
        other.owner !== claim.owner &&
        other.time !== null &&
        claim.time !== null &&
        other.time < claim.time,
    );
    if (earlierDeparture !== undefined) {
      const arrivalEvent = orderedKnown.find(
        (event) =>
          event.event_type === "rename" &&
          event.entity_id === claim.owner &&
          event.new_slug === claim.slug &&
          eventTimeBetween(event, earlierDeparture.time, claim.time),
      );
      const hasCaptureEvidence = captureEvidenceFor(
        claim.owner, claim.slug, earlierDeparture.time, claim.time,
      );
      if (arrivalEvent !== undefined || hasCaptureEvidence) continue;
    }
    const prior = occupant.get(claim.slug);
    if (prior !== undefined && prior !== claim.owner) {
      throw new Error(
        `lifecycle timeline pre-history occupancy conflict for ${claim.slug}: `
        + `${prior} and ${claim.owner} both predate recorded history`,
      );
    }
    occupant.set(claim.slug, claim.owner);
  }
  for (const slug of storedOwners.keys()) {
    if (occupant.get(slug) !== undefined || (arrivals.get(slug) ?? new Set()).size > 0) continue;
    const stored = [...(storedOwners.get(slug) ?? [])][0];
    if (stored !== undefined) occupant.set(slug, stored);
  }
  for (const event of orderedKnown) {
    if (occupant.get(event.old_slug) === null) {
      const priorDeparture = [...orderedKnown]
        .filter(
          (other) =>
            other.old_slug === event.old_slug &&
            parseUtcMillis(other.observed_at) !== null &&
            parseUtcMillis(event.observed_at) !== null &&
            parseUtcMillis(other.observed_at) < parseUtcMillis(event.observed_at),
        )
        .pop();
      if (
        priorDeparture !== undefined &&
        captureEvidenceFor(
          event.entity_id, event.old_slug,
          parseUtcMillis(priorDeparture.observed_at), parseUtcMillis(event.observed_at),
        )
      ) {
        occupant.set(event.old_slug, event.entity_id);
      }
    }
    const oldOccupant = occupant.get(event.old_slug);
    if (oldOccupant !== undefined && oldOccupant !== event.entity_id) {
      throw new Error(
        `lifecycle timeline departure conflict for ${event.old_slug}: `
        + `${event.entity_id} departed slug occupied by ${oldOccupant} at ${event.observed_at}`,
      );
    }
    occupant.set(event.old_slug, null);
    if (event.event_type === "rename") {
      const newOccupant = occupant.get(event.new_slug);
      if (newOccupant !== undefined && newOccupant !== null && newOccupant !== event.entity_id) {
        throw new Error(
          `lifecycle destination ownership conflict for ${event.new_slug}: `
          + `${event.entity_id} cannot rename into slug occupied by ${newOccupant} at ${event.observed_at}`,
        );
      }
      occupant.set(event.new_slug, event.entity_id);
    }
  }
  const terminalRetired = terminalRetiredPairs(knownEvents);
  for (const event of newEvents) {
    if (event.event_type !== "rename") continue;
    const destination = event.new_slug;
    for (const owner of storedOwners.get(destination) ?? []) {
      if (
        owner !== event.entity_id &&
        !terminalRetired.has(`${owner}\0${destination}`) &&
        occupant.get(destination) !== owner
      ) {
        throw new Error(
          `lifecycle destination ownership conflict for ${destination}: `
          + `${event.entity_id} cannot rename into slug owned by ${owner}`,
        );
      }
    }
  }
}

function isRetiredProjection(current) {
  return isPlainObject(current) && ["renamed", "tombstoned", "deleted"].includes(current.status);
}

function isSupersededDeparture({current, event, orderedKnown}) {
  const slug = event.old_slug;
  let latestSlugDeparture = null;
  let latestSlugIndex = -1;
  for (let i = 0; i < orderedKnown.length; i += 1) {
    const candidate = orderedKnown[i];
    if (candidate.old_slug === slug || candidate.new_slug === slug) latestSlugIndex = i;
    if (candidate.old_slug === slug) latestSlugDeparture = candidate;
  }
  const eventIndex = orderedKnown.findIndex(
    (candidate) => lifecycleEventIdentity(candidate) === lifecycleEventIdentity(event),
  );
  if (latestSlugIndex !== -1 && eventIndex !== -1 && latestSlugIndex > eventIndex) {
    return {superseded: true, latest: latestSlugDeparture};
  }
  const isLegacyMarker = isRetiredProjection(current);
  if (isLegacyMarker) {
    const markerAt = parseUtcMillis(
      current.renamed_at || current.tombstoned_at || current.deleted_at
      || current.observed_at || current.updated_at,
    );
    const eventAt = parseUtcMillis(event.observed_at);
    if (markerAt === null) {
      return {superseded: true, latest: latestSlugDeparture};
    }
    if (eventAt !== null && markerAt > eventAt) {
      return {superseded: true, latest: latestSlugDeparture};
    }
  }
  return {superseded: false, latest: latestSlugDeparture};
}

function materializeLatestDepartureMarker({currentPath, entityPath, current, latest, runId}) {
  if (current !== null || latest === null) return;
  const marker = {
    ...(current ?? {schema_version: 1, fullname: latest.old_slug}),
    entity_id: latest.entity_id,
    observed_at: latest.observed_at,
    run_id: latest.run_id ?? runId,
  };
  if (latest.event_type === "rename") {
    marker.status = "renamed";
    marker.renamed_to = latest.new_slug;
  } else {
    marker.status = "tombstoned";
    marker.tombstoned_at = latest.observed_at;
  }
  atomicWriteBytes(currentPath, canonicalCorpusJsonBytes(marker));
  atomicWriteBytes(entityPath, Buffer.from(`${latest.entity_id}\n`, "utf8"));
}

function applyLifecycleEvents({branchRoot, index, events, newEvents, knownEvents, runId, activeCaptureOwners, site}) {
  const orderedKnown = orderLifecycleEvents(knownEvents);
  const knownEntities = new Set(orderedKnown.map((event) => event.entity_id));
  for (const event of events) {
    const currentPath = path.join(branchRoot, "pages", event.old_slug, "current.json");
    const entityPath = path.join(branchRoot, "pages", event.old_slug, "entity_id.txt");
    const current = readJsonIfExists(currentPath);
    const fileOwner = fs.existsSync(entityPath) ? readEntityIdFile(branchRoot, event.old_slug) : null;
    if (current !== null && isPlainObject(current) && current.entity_id !== undefined) {
      const currentOwner = validateOwnerEntityId(current.entity_id, "current.json entity_id");
      if (fileOwner !== null && fileOwner !== currentOwner) {
        throw new Error(
          `inconsistent current.json and entity_id.txt for ${event.old_slug}: `
          + `${currentOwner} != ${fileOwner}`,
        );
      }
    }
  }
  validateOccupancyTimeline({branchRoot, index, knownEvents, newEvents, activeCaptureOwners});
  const renameAliases = new Map();
  const touchedEntities = new Set();
  for (const event of events) {
    const pageDir = path.join(branchRoot, "pages", event.old_slug);
    const currentPath = path.join(pageDir, "current.json");
    const entityPath = path.join(pageDir, "entity_id.txt");
    const current = readJsonIfExists(currentPath);
    const claimedByDistinctCapture =
      activeCaptureOwners.get(event.old_slug) !== undefined &&
      activeCaptureOwners.get(event.old_slug) !== event.entity_id;
    const ownedByDistinctEntity =
      current !== null &&
      (!current.status || current.status === "active") &&
      current.entity_id !== event.entity_id;
    const fileOwner = fs.existsSync(entityPath) ? readEntityIdFile(branchRoot, event.old_slug) : null;
    const departureState = isSupersededDeparture({current, event, orderedKnown});
    const terminalOwner = departureState.latest?.entity_id ?? null;
    const terminalReconstruction =
      current === null &&
      departureState.superseded &&
      terminalOwner !== null &&
      fileOwner === terminalOwner;
    const distinctFileOwner =
      fileOwner !== null &&
      fileOwner !== event.entity_id &&
      !terminalReconstruction &&
      !isRetiredProjection(current);
    const distinctIndexOwner = Object.values(index.entities).some(
      (entity) =>
        isPlainObject(entity) &&
        entity.status === "active" &&
        entity.current_fullname === event.old_slug &&
        entity.entity_id !== event.entity_id,
    );
    const mayRetireProjection =
      !claimedByDistinctCapture &&
      !ownedByDistinctEntity &&
      !distinctFileOwner &&
      !distinctIndexOwner;
    let {entity, entityId} = indexEntityForEvent(
      index, event, mayRetireProjection && !claimedByDistinctCapture, {site, runId, knownEntities},
    );
    if (entity === null) {
      entity = sanitizeIndexEntity(
        {
          entity_id: entityId,
          site,
          entity_type: "page",
          created_at: event.observed_at,
          first_seen_at: event.observed_at,
          current_fullname: event.event_type === "rename" ? event.new_slug : event.old_slug,
          current_title: "",
          status: "active",
          aliases: {fullnames: [], titles: [], created_by_values: []},
          flags: [],
        },
        {site, runId, observedAt: event.observed_at},
      );
      index.entities[entityId] = entity;
    }
    touchedEntities.add(entityId);
    const supersededMarker = mayRetireProjection && departureState.superseded;
    if (event.event_type === "rename") {
      if (mayRetireProjection && !supersededMarker) {
        atomicWriteBytes(
          currentPath,
          canonicalCorpusJsonBytes({
            ...(current ?? {schema_version: 1, fullname: event.old_slug}),
            status: "renamed",
            renamed_to: event.new_slug,
            entity_id: entityId,
            observed_at: event.observed_at,
            run_id: runId,
          }),
        );
        if (fs.existsSync(entityPath) || current === null) {
          atomicWriteBytes(entityPath, Buffer.from(`${entityId}\n`, "utf8"));
        }
      } else if (supersededMarker && current === null) {
        materializeLatestDepartureMarker({currentPath, entityPath, current, latest: departureState.latest, runId});
      }
      const aliases = renameAliases.get(entityId) ?? [];
      pushUnique(aliases, event.old_slug);
      pushUnique(aliases, event.new_slug);
      renameAliases.set(entityId, aliases);
      entity.aliases ??= {fullnames: [], titles: [], created_by_values: []};
      entity.aliases.fullnames ??= [];
      for (const alias of aliases) pushUnique(entity.aliases.fullnames, alias);
      if (entity.current_fullname === event.old_slug || !entity.current_fullname) {
        entity.current_fullname = event.new_slug;
      }
      continue;
    }
    if (mayRetireProjection && !supersededMarker) {
      atomicWriteBytes(
        currentPath,
        canonicalCorpusJsonBytes({
          ...(current ?? {schema_version: 1, fullname: event.old_slug}),
          status: "tombstoned",
          entity_id: entityId,
          tombstoned_at: event.observed_at,
          run_id: runId,
        }),
      );
      if (fs.existsSync(entityPath) || current === null) {
        atomicWriteBytes(entityPath, Buffer.from(`${entityId}\n`, "utf8"));
      }
    } else if (supersededMarker && current === null) {
      materializeLatestDepartureMarker({currentPath, entityPath, current, latest: departureState.latest, runId});
    }
  }
  const terminalByEntity = new Map();
  for (const event of orderLifecycleEvents(knownEvents)) {
    terminalByEntity.set(event.entity_id, event);
  }
  for (const entityId of touchedEntities) {
    const entity = index.entities[entityId];
    const terminal = terminalByEntity.get(entityId);
    if (!isPlainObject(entity) || terminal === undefined) continue;
    if (terminal.event_type === "tombstone") {
      entity.status = "tombstoned";
    } else {
      entity.status = "active";
      const existing = Date.parse(entity.last_status_confirmed_at ?? "");
      const incoming = parseUtcMillis(terminal.observed_at);
      if (!Number.isFinite(existing) || incoming === null || incoming > existing) {
        entity.current_fullname = terminal.new_slug;
      }
    }
    updateEntityFreshness(entity, {observedAt: terminal.observed_at, runId});
  }
  return renameAliases;
}

function readJsonIfExists(filePath) {
  if (!fs.existsSync(filePath)) return null;
  return JSON.parse(fs.readFileSync(filePath, "utf8"));
}

function classifyChange(branchRoot, fullname, meta, contentSha256) {
  const pageDir = path.join(branchRoot, "pages", fullname);
  const previousMeta = readJsonIfExists(path.join(pageDir, "meta.json"));
  const previousSourcePath = path.join(pageDir, "source.wikidot.txt");
  if (previousMeta === null || !fs.existsSync(previousSourcePath)) return ["first_seen"];
  const previousContentSha256 = `sha256:${sha256Hex(fs.readFileSync(previousSourcePath))}`;
  if (previousContentSha256 !== contentSha256) return ["content"];
  if ((previousMeta.dependency_digest ?? null) !== (meta.dependency_digest ?? null)) {
    return ["dependency"];
  }
  const metadataChanged =
    previousMeta.title !== meta.title ||
    previousMeta.updated_at !== meta.updated_at ||
    previousMeta.rating !== meta.rating ||
    previousMeta.revisions !== meta.revisions ||
    JSON.stringify(previousMeta.tags ?? []) !== JSON.stringify(meta.tags ?? []);
  return metadataChanged ? ["metadata"] : [];
}

class ExportRun {
  constructor({exportRoot, branch, site, runId, profile, startedAt, transport}) {
    this.branchRoot = path.join(exportRoot, branch);
    this.site = site;
    this.branch = branch;
    this.runId = runId;
    this.profile = profile;
    this.startedAt = startedAt;
    this.transport = transport;
    this.responseCount = 0;
    this.runDir = path.join(this.branchRoot, "_runs", runId);
    this.responsesPath = path.join(this.runDir, "responses.ndjson");
    this.manifestPath = path.join(this.runDir, "manifest.json");
    fs.mkdirSync(path.join(this.branchRoot, "_objects", "sha256"), {recursive: true});
    fs.mkdirSync(this.runDir, {recursive: true});
    fs.mkdirSync(path.join(this.branchRoot, "pages"), {recursive: true});
    fs.mkdirSync(path.join(this.branchRoot, "by-uuid"), {recursive: true});
    if (!fs.existsSync(this.responsesPath)) fs.writeFileSync(this.responsesPath, "");
    this.writeManifest({status: "running"});
  }

  manifest(extra = {}) {
    return {
      schema_version: 1,
      run_id: this.runId,
      site: this.site,
      branch: this.branch,
      branch_root: this.branchRoot,
      profile: this.profile,
      transport: this.transport,
      status: "running",
      started_at: this.startedAt,
      response_count: this.responseCount,
      failures: [],
      counts: {},
      complete_gate: {},
      ...extra,
    };
  }

  writeManifest(extra) {
    atomicWriteBytes(this.manifestPath, canonicalCorpusJsonBytes(this.manifest(extra)));
  }

  recordResponse({method, request, payload, receivedAt}) {
    const redactions = [];
    const canonicalPayload = canonicalizeCaptureValue(payload, "payload", redactions);
    const bytes = canonicalCorpusJsonBytes(canonicalPayload);
    const digest = sha256Hex(bytes);
    const objectPath = `_objects/sha256/${digest.slice(0, 2)}/${digest}.json`;
    writeImmutableBytes(path.join(this.branchRoot, objectPath), bytes, method);
    const reference = {
      method,
      object_path: objectPath,
      payload_sha256: `sha256:${digest}`,
      redactions,
    };
    const envelope = {
      schema_version: 1,
      run_id: this.runId,
      method,
      request: canonicalizeCaptureValue(request, "request", []),
      received_at: receivedAt,
      payload_object: objectPath,
      payload_sha256: reference.payload_sha256,
      redactions,
    };
    fs.appendFileSync(this.responsesPath, canonicalCorpusJsonBytes(envelope));
    this.responseCount += 1;
    return reference;
  }
}

export function exportCorpusCaptures({
  exportRoot,
  branch,
  site,
  runId,
  captures,
  identityCorpusRoot = null,
  profile = CORPUS_CAPTURE_EXPORT_PROFILE,
  startedAt = new Date().toISOString(),
  finishedAt = null,
  allowEmptyHtml = false,
  transport = null,
  lifecycleEvents = null,
}) {
  assertSafeBranch(branch);
  if (typeof site !== "string" || site.length === 0) {
    throw new Error("site must be a non-empty string");
  }
  if (BRANCH_SITES[branch]) {
    const allowed = branch === "jp"
      ? [BRANCH_SITES[branch], "scpaiueouiuiuiui"]
      : [BRANCH_SITES[branch]];
    if (!allowed.includes(site)) {
      throw new Error(
        `branch/site mismatch: branch ${branch} expects site ${allowed.join(" or ")}, got ${site}`,
      );
    }
  }
  if (typeof runId !== "string" || runId.length === 0 || runId.includes("/") || runId.includes("\\")) {
    throw new Error("run id must be one safe path component");
  }
  if (!Array.isArray(captures)) {
    throw new Error("captures must be an array");
  }
  for (const capture of captures) {
    const payload = capture?.payload;
    if (!isPlainObject(payload)) continue;
    if (typeof payload.branch === "string" && payload.branch && payload.branch !== branch) {
      throw new Error(`capture branch mismatch: ${payload.branch} != ${branch}`);
    }
    if (typeof payload.site === "string" && payload.site && payload.site !== site && BRANCH_SITES[branch]) {
      const allowed = branch === "jp"
        ? [BRANCH_SITES[branch], "scpaiueouiuiuiui"]
        : [BRANCH_SITES[branch]];
      if (!allowed.includes(payload.site)) {
        throw new Error(`capture site mismatch for ${payload.fullname}: ${payload.site} not in ${allowed}`);
      }
    }
  }
  const allEvents = collectLifecycleEvents(captures, lifecycleEvents);
  if (allEvents.some((event) => event.branch !== branch)) {
    throw new Error(`lifecycle event branch mismatch: expected ${branch}`);
  }
  const events = allEvents.map((event) => ({...event, run_id: runId}));
  if (captures.length === 0 && events.length === 0) {
    throw new Error("at least one capture or lifecycle event is required");
  }

  const exportable = [];
  const notExportable = [];
  for (const capture of captures) {
    const problem = rawCapturePayloadProblem(capture?.payload, {allowEmptyHtml});
    if (problem !== null) {
      notExportable.push({
        fullname: typeof capture?.payload?.fullname === "string" ? capture.payload.fullname : null,
        reason: problem,
      });
      continue;
    }
    if (capture.meta_payload !== undefined && capture.meta_payload !== null) {
      if (!isPlainObject(capture.meta_payload)) {
        notExportable.push({fullname: capture.payload.fullname, reason: "meta_payload is not a JSON object"});
        continue;
      }
    }
    exportable.push(capture);
  }
  if (exportable.length === 0 && events.length === 0) {
    return {
      run_id: runId,
      branch_root: path.join(exportRoot, branch),
      exported: [],
      not_exportable: notExportable,
      response_count: 0,
      lifecycle_event_count: 0,
    };
  }

  const inputTransports = [...new Set(
    exportable
      .map((capture) =>
        typeof capture.transport === "string" && capture.transport.trim()
          ? capture.transport.trim()
          : null,
      )
      .filter((value) => value !== null),
  )];
  const effectiveTransport =
    (typeof transport === "string" && transport.trim() ? transport.trim() : null) ??
    inputTransports[0] ??
    "xmlrpc";
  const identityBranchRoot =
    identityCorpusRoot === null ? null : path.join(identityCorpusRoot, branch);
  const run = new ExportRun({
    exportRoot, branch, site, runId, profile, startedAt,
    transport: effectiveTransport,
  });
  const index = loadIndex(run.branchRoot);
  const branchHistory = readJsonIfExists(path.join(run.branchRoot, "lifecycle-events.json"));
  if (branchHistory !== null) {
    if (branchHistory.branch !== branch) {
      throw new Error(
        `lifecycle events branch mismatch: ${branchHistory.branch} != ${branch}`,
      );
    }
    if (!Array.isArray(branchHistory.events)) {
      throw new Error(`lifecycle events has no events list: ${path.join(run.branchRoot, "lifecycle-events.json")}`);
    }
  }
  const historyEvents = collectLifecycleEvents([], branchHistory?.events ?? []);
  for (const event of historyEvents) {
    if (event.branch !== branch) {
      throw new Error(`lifecycle event branch mismatch: ${event.branch} != ${branch}`);
    }
  }
  const eventIdentity = (event) => {
    const {run_id: _runId, ...identity} = event;
    return stableStringify(identity);
  };
  const historyKeys = new Set(historyEvents.map(eventIdentity));
  const newEvents = events.filter((event) => !historyKeys.has(eventIdentity(event)));
  const knownEventsByKey = new Map();
  for (const event of [...historyEvents, ...events]) {
    const key = lifecycleEventIdentity(event);
    if (!knownEventsByKey.has(key)) knownEventsByKey.set(key, event);
  }
  const knownEvents = orderLifecycleEvents([...knownEventsByKey.values()]);
  const terminalRetired = terminalRetiredPairs(knownEvents);
  const retired = new Set([
    ...terminalRetired,
    ...readProjectionRetirements(run.branchRoot, branch, events),
  ]);
  const effectiveEvents = newEvents.filter(
    (event) => terminalRetired.has(`${event.entity_id}\0${event.old_slug}`),
  );
  for (const capture of exportable) {
    const topOwner = capture.owner_entity_id ?? null;
    const embeddedOwner = capture.payload.owner_entity_id ?? null;
    if (topOwner !== null && embeddedOwner !== null) {
      const topLevel = validateOwnerEntityId(topOwner, "capture.owner_entity_id");
      const embedded = validateOwnerEntityId(embeddedOwner, "payload.owner_entity_id");
      if (topLevel !== embedded) {
        throw new Error(
          `conflicting capture.owner_entity_id and payload.owner_entity_id for `
          + `${capture.payload.fullname}: ${topLevel} != ${embedded}`,
        );
      }
    }
  }
  const activeCaptureOwners = new Map();
  const activeExportable = [];
  for (const capture of exportable) {
    const payload = capture.payload;
    const rawOwner = capture.owner_entity_id ?? payload.owner_entity_id;
    if (
      isPlainObject(payload) &&
      typeof payload.fullname === "string" &&
      rawOwner !== undefined &&
      rawOwner !== null &&
      payload.lifecycle_status !== "tombstoned"
    ) {
      const owner = validateOwnerEntityId(rawOwner);
      if (retired.has(`${owner}\0${payload.fullname}`)) {
        if (effectiveEvents.some((event) =>
          event.event_type === "tombstone" &&
          event.entity_id === owner && event.old_slug === payload.fullname,
        )) {
          throw new Error(
            `active capture conflicts with lifecycle retirement for ${owner} at ${payload.fullname}`,
          );
        }
        continue;
      }
      activeCaptureOwners.set(payload.fullname, owner);
    }
    activeExportable.push(capture);
  }
  const renameAliases = applyLifecycleEvents({
    branchRoot: run.branchRoot, index, events: effectiveEvents,
    newEvents: effectiveEvents, knownEvents, runId, activeCaptureOwners, site,
  });
  const exported = [];

  for (const capture of activeExportable) {
    const payload = capture.payload;
    const capturedOwner = capture.owner_entity_id ?? null;
    const embeddedOwner = payload.owner_entity_id ?? null;
    if (capturedOwner !== null && embeddedOwner !== null) {
      const topLevel = validateOwnerEntityId(capturedOwner, "capture.owner_entity_id");
      const embedded = validateOwnerEntityId(embeddedOwner, "payload.owner_entity_id");
      if (topLevel !== embedded) {
        throw new Error(
          `conflicting capture.owner_entity_id and payload.owner_entity_id for ${payload.fullname}: `
          + `${topLevel} != ${embedded}`,
        );
      }
    }
    const rawOwner = capturedOwner ?? embeddedOwner;
    const ownerEntityId = rawOwner !== null ? validateOwnerEntityId(rawOwner) : null;
    const fullname = payload.fullname;
    const receivedAt = capture.received_at ?? startedAt;
    const canonicalPayload = canonicalizeCaptureValue(payload, "payload", []);
    const metaPayload =
      capture.meta_payload ?? deriveMetaProjection(canonicalPayload);
    const canonicalMetaPayload = canonicalizeCaptureValue(metaPayload, "payload", []);

    const metaReference = run.recordResponse({
      method: "pages.get_meta",
      request: {site, pages: [fullname]},
      payload: canonicalMetaPayload,
      receivedAt,
    });
    const pageReference = run.recordResponse({
      method: "pages.get_one",
      request: {site, page: fullname},
      payload: canonicalPayload,
      receivedAt,
    });
    const captureId = sha256Hex(
      `${metaReference.payload_sha256}|${pageReference.payload_sha256}`,
    );
    const contentSha256 = `sha256:${sha256Hex(Buffer.from(payload.content, "utf8"))}`;
    const meta = deriveMetaProjection(canonicalPayload);

    const entityId =
      resolveEntityId({
        branchRoot: run.branchRoot,
        identityBranchRoot,
        site,
        fullname,
        ownerEntityId,
        lifecycleEvents: knownEvents,
      }) ?? crypto.randomUUID();

    const changeKinds = classifyChange(run.branchRoot, fullname, meta, contentSha256);

    const pageDir = path.join(run.branchRoot, "pages", fullname);
    fs.mkdirSync(pageDir, {recursive: true});
    atomicWriteBytes(path.join(pageDir, "source.wikidot.txt"), Buffer.from(payload.content, "utf8"));
    atomicWriteBytes(path.join(pageDir, "meta.json"), prettyCorpusJsonBytes(meta));
    atomicWriteBytes(path.join(pageDir, "entity_id.txt"), Buffer.from(`${entityId}\n`, "utf8"));
    atomicWriteBytes(path.join(pageDir, "api-response.json"), canonicalCorpusJsonBytes(canonicalPayload));
    atomicWriteBytes(path.join(pageDir, "html.xmlrpc.html"), Buffer.from(payload.html, "utf8"));

    const snapshot = {
      schema_version: 1,
      capture_id: captureId,
      run_id: runId,
      observed_at: receivedAt,
      fullname,
      entity_id: entityId,
      get_meta_response: metaReference,
      get_one_response: pageReference,
      content_sha256: contentSha256,
      html_capture_method:
        typeof canonicalPayload.html_capture_method === "string"
          ? canonicalPayload.html_capture_method
          : null,
      dependency_digest:
        typeof canonicalPayload.dependency_digest === "string"
          ? canonicalPayload.dependency_digest
          : null,
    };
    const snapshotPath = path.join(
      run.branchRoot, "by-uuid", entityId, "snapshots", `${captureId}.json`,
    );
    writeSnapshotBytes(snapshotPath, canonicalCorpusJsonBytes(snapshot), "page snapshot");

    const current = {
      schema_version: 1,
      run_id: runId,
      entity_id: entityId,
      capture_id: captureId,
      payload_sha256: pageReference.payload_sha256,
      fullname,
      status: "active",
    };
    atomicWriteBytes(path.join(pageDir, "current.json"), canonicalCorpusJsonBytes(current));

    if (changeKinds.length > 0) {
      const observation = {
        obs_id: crypto.randomUUID(),
        observed_at: receivedAt,
        run_id: runId,
        change_kinds: changeKinds,
        fullname,
        title: meta.title,
        created_by: typeof meta.created_by === "string" ? meta.created_by : "",
        updated_at: meta.updated_at,
        content_sha256: contentSha256,
        rating: Number.isInteger(meta.rating) ? meta.rating : null,
        revisions: Number.isInteger(meta.revisions) ? meta.revisions : null,
        tags: Array.isArray(meta.tags) ? meta.tags : [],
        status: "active",
      };
      const observationsPath = path.join(
        run.branchRoot, "by-uuid", entityId, "observations.ndjson",
      );
      fs.mkdirSync(path.dirname(observationsPath), {recursive: true});
      fs.appendFileSync(observationsPath, observationLineBytes(observation));
    }

    const indexEntity = upsertIndexEntity(index, {
      entityId, site, meta, contentSha256, observedAt: receivedAt, runId,
    });
    for (const alias of renameAliases.get(entityId) ?? []) {
      pushUnique(indexEntity.aliases.fullnames, alias);
    }
    run.writeManifest({status: "running"});
    exported.push({fullname, entity_id: entityId, capture_id: captureId});
  }

  const lifecyclePayload = {
    schema_version: 1,
    branch,
    run_id: runId,
    events: events.map((event) => ({...event, run_id: runId})),
  };
  const lifecycleBytes = prettyCorpusJsonBytes(lifecyclePayload);
  atomicWriteBytes(path.join(run.branchRoot, "runs", runId, "lifecycle-events.json"), lifecycleBytes);
  atomicWriteBytes(path.join(run.runDir, "lifecycle-events.json"), lifecycleBytes);
  const mergedLifecyclePath = path.join(run.branchRoot, "lifecycle-events.json");
  const existingLifecycle = readJsonIfExists(mergedLifecyclePath);
  const existingEvents = Array.isArray(existingLifecycle?.events)
    ? existingLifecycle.events
    : [];
  const mergedByKey = new Map();
  for (const event of [...existingEvents, ...lifecyclePayload.events]) {
    const key = lifecycleEventIdentity(event);
    if (!mergedByKey.has(key)) mergedByKey.set(key, event);
  }
  const mergedEvents = orderLifecycleEvents([...mergedByKey.values()]);
  atomicWriteBytes(
    mergedLifecyclePath,
    prettyCorpusJsonBytes({
      schema_version: 1,
      branch,
      run_id: runId,
      events: mergedEvents,
    }),
  );

  for (const [entityId, entity] of Object.entries(index.entities)) {
    index.entities[entityId] = sanitizeIndexEntity(entity, {
      site, runId, observedAt: startedAt,
    });
  }
  atomicWriteBytes(path.join(run.branchRoot, "index.json"), prettyCorpusJsonBytes(index));
  run.writeManifest({
    status: "targeted",
    exit_code: 0,
    finished_at: finishedAt ?? new Date().toISOString(),
    counts: {
      pages_committed: exported.length,
      pages_not_exportable: notExportable.length,
      responses: run.responseCount,
    },
    complete_gate: {targeted_scope: true, no_failures: true, no_pending: true},
    ...(inputTransports.length > 1 ? {capture_transports: inputTransports} : {}),
    lifecycle_event_count: events.length,
  });

  return {
    run_id: runId,
    branch_root: run.branchRoot,
    exported,
    not_exportable: notExportable,
    response_count: run.responseCount,
    transport: effectiveTransport,
    lifecycle_event_count: events.length,
  };
}

export function readStoredCorpusCapture(
  corpusRoot,
  branch,
  fullname,
  {allowEmptyHtml = false} = {},
) {
  assertSafeBranch(branch);
  assertSafePageFullname(fullname);
  const branchRoot = path.join(corpusRoot, branch);
  const pageDir = path.join(branchRoot, "pages", fullname);
  if (!fs.existsSync(pageDir)) {
    return {ok: false, fullname, reason: "page is not present in the stored corpus"};
  }
  const apiResponsePath = path.join(pageDir, "api-response.json");
  if (!fs.existsSync(apiResponsePath)) {
    return {
      ok: false,
      fullname,
      reason: "no stored raw capture (api-response.json missing); stored form is a digested projection",
    };
  }
  let payload;
  try {
    payload = JSON.parse(fs.readFileSync(apiResponsePath, "utf8"));
  } catch (error) {
    return {ok: false, fullname, reason: `stored api-response.json is unreadable: ${error.message}`};
  }
  const problem = rawCapturePayloadProblem(payload, {allowEmptyHtml});
  if (problem !== null) {
    return {ok: false, fullname, reason: `stored api-response.json is not a raw capture: ${problem}`};
  }

  let metaPayload = null;
  let receivedAt = null;
  let ownerEntityId = null;
  const current = readJsonIfExists(path.join(pageDir, "current.json"));
  if (current !== null && typeof current.capture_id === "string" && typeof current.entity_id === "string") {
    ownerEntityId = current.entity_id;
    const snapshot = readJsonIfExists(
      path.join(branchRoot, "by-uuid", current.entity_id, "snapshots", `${current.capture_id}.json`),
    );
    if (snapshot !== null) {
      receivedAt = typeof snapshot.observed_at === "string" ? snapshot.observed_at : null;
      const objectPath = snapshot.get_meta_response?.object_path;
      if (typeof objectPath === "string") {
        const metaObject = readJsonIfExists(path.join(branchRoot, objectPath));
        if (metaObject !== null) metaPayload = metaObject;
      }
    }
  }
  ownerEntityId ??= readEntityIdFile(branchRoot, fullname);
  return {
    ok: true,
    capture: {
      fullname,
      transport: "stored-capture",
      received_at: receivedAt,
      owner_entity_id: ownerEntityId,
      payload,
      meta_payload: metaPayload,
    },
  };
}

export function listStoredCorpusPages(corpusRoot, branch) {
  assertSafeBranch(branch);
  const pagesDir = path.join(corpusRoot, branch, "pages");
  if (!fs.existsSync(pagesDir)) return [];
  return fs
    .readdirSync(pagesDir, {withFileTypes: true})
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort(codePointCompare);
}
