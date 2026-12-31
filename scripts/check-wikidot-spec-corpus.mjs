import {existsSync, readFileSync, readdirSync} from "node:fs"

const rootUrl = new URL("../", import.meta.url)
const specUrl = new URL("../docs/wikidot-specifications/", import.meta.url)
const evidenceDirUrl = new URL("../docs/wikidot-specifications/conformance/", import.meta.url)
const hex64 = /^[0-9a-f]{64}$/u
const corpusPrefix = "~/src/Rokurolize/scp-wiki-translation/corpus/www/pages/"
const roles = new Set(["canonical", "supporting", "redirect", "invocation-only", "included", "legacy", "site-navigation-example", "template-example"])
const templates = new Map([["wiki-syntax", "wikidot-syntax"], ["data-forms", "data-forms"], ["module", "wikidot-module"], ["api", "wikidot-api"], ["platform", "wikidot-platform"], ["site-structure", "wikidot-site-structure"], ["layout", "wikidot-layout"]])
const categoryPrefixes = new Map([["wiki-syntax", "syntax-"], ["data-forms", "data-forms-"], ["module", "module-"], ["api", "api-"]])

function readJson(url) {
  return JSON.parse(readFileSync(url, "utf8"))
}

function object(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value)
}

function sourceKey(source) {
  return JSON.stringify([source?.path, source?.start_line, source?.end_line, source?.role, source?.source_sha256])
}

function evidenceKey(source) {
  return JSON.stringify([source?.source_path, source?.start_line, source?.end_line, source?.role, source?.source_sha256])
}

function multiset(values) {
  const counts = new Map()
  for (const value of values) counts.set(value, (counts.get(value) ?? 0) + 1)
  return counts
}

function sameMultiset(left, right) {
  const a = multiset(left)
  const b = multiset(right)
  if (a.size !== b.size) return false
  for (const [key, count] of a) if (b.get(key) !== count) return false
  return true
}

export function validateSpecificationCorpus(root = rootUrl) {
  const errors = []
  const spec = new URL("docs/wikidot-specifications/", root)
  const catalog = readJson(new URL("catalog.json", spec))
  const live = readJson(new URL("live-observations.json", spec))
  const detailed = readJson(new URL("detailed-feature-contracts.json", spec))
  if (catalog.schema_version !== 1 || !Array.isArray(catalog.features)) errors.push("catalog.json: invalid schema document")
  if (live.schema !== "wikijump.wikidot_live_observations.v1" || !Array.isArray(live.observations)) errors.push("live-observations.json: invalid schema document")
  if (detailed.schema !== "wikijump.wikidot_detailed_feature_contracts.v1" || !object(detailed.features)) errors.push("detailed-feature-contracts.json: invalid schema document")
  const features = new Map()
  if (Array.isArray(catalog.features)) {
    for (const feature of catalog.features) {
      if (!object(feature)) {
        errors.push("catalog.json: feature row must be an object")
        continue
      }
      features.set(feature.id, feature)
    }
  }
  const observations = new Set()
  if (Array.isArray(live.observations)) {
    for (const observation of live.observations) {
      if (!object(observation)) {
        errors.push("live-observations.json: observation row must be an object")
        continue
      }
      observations.add(observation.id)
    }
  }
  for (const [id, feature] of features) {
    for (const oid of feature.live_observation_ids ?? []) if (!observations.has(oid)) errors.push(`${id}: unknown live observation ${oid}`)
  }
  for (const id of Object.keys(detailed.features ?? {})) if (!features.has(id)) errors.push(`detailed-feature-contracts.json: unknown feature ${id}`)

  const evidenceDir = new URL("conformance/", spec)
  if (!existsSync(evidenceDir)) {
    errors.push("conformance evidence directory is missing")
    return errors
  }
  const artifacts = readdirSync(evidenceDir).filter((name) => name.endsWith(".json")).sort()
  if (artifacts.length === 0) errors.push("conformance evidence directory has no JSON artifacts")
  const covered = new Map()
  for (const name of artifacts) {
    const artifactUrl = new URL(`conformance/${name}`, spec)
    const artifact = readJson(artifactUrl)
    if (artifact.schema !== "wikijump.wikidot_spec_corpus_evidence.v1") errors.push(`${name}: invalid schema`)
    if (typeof artifact.batch !== "string" || artifact.batch.length === 0) errors.push(`${name}: invalid batch`)
    if (!Array.isArray(artifact.features) || artifact.features.length === 0) {
      errors.push(`${name}: features must be a non-empty array`)
      continue
    }
    const ids = artifact.features.map((feature) => feature?.id)
    if (new Set(ids).size !== ids.length) errors.push(`${name}: duplicate feature id`)
    if (JSON.stringify(ids) !== JSON.stringify([...ids].sort())) errors.push(`${name}: features must be sorted by id`)
    for (const feature of artifact.features) {
      const id = feature?.id ?? "<invalid>"
      if (!object(feature)) {
        errors.push(`${name}:${id}: feature row must be an object`)
        continue
      }
      if (covered.has(id)) errors.push(`${name}:${id}: already covered by ${covered.get(id)}`)
      covered.set(id, name)
      const catalogFeature = features.get(id)
      if (!catalogFeature) {
        errors.push(`${name}:${id}: unknown catalog feature`)
        continue
      }
      if (feature.category !== catalogFeature.category) errors.push(`${name}:${id}: category does not match catalog`)
      if (feature.contract_template !== templates.get(feature.category)) errors.push(`${name}:${id}: invalid contract template`)
      const prefix = categoryPrefixes.get(feature.category)
      if (prefix && !id.startsWith(prefix)) errors.push(`${name}:${id}: id does not match category prefix`)
      if (typeof feature.specification_source !== "string" || feature.specification_source.length === 0) errors.push(`${name}:${id}: invalid specification source`)
      if (typeof feature.behavioral_authority !== "string" || feature.behavioral_authority.length === 0) errors.push(`${name}:${id}: invalid behavioral authority`)
      if (!Array.isArray(feature.implementation_notes) || feature.implementation_notes.some((note) => typeof note !== "string" || note.length === 0)) errors.push(`${name}:${id}: invalid implementation notes`)
      if (!Array.isArray(feature.additional_live_notes) || feature.additional_live_notes.some((note) => !object(note) || typeof note.title !== "string" || typeof note.text !== "string" || !note.title || !note.text)) errors.push(`${name}:${id}: invalid additional live notes`)
      if (!Array.isArray(feature.evidence)) {
        errors.push(`${name}:${id}: evidence must be an array`)
        continue
      }
      if (feature.evidence.length === 0 && (catalogFeature.sources ?? []).length > 0) errors.push(`${name}:${id}: catalog-sourced feature is missing evidence`)
      const labels = new Set()
      for (const evidence of feature.evidence) {
        const label = evidence?.label ?? "<invalid>"
        if (!object(evidence)) {
          errors.push(`${name}:${id}:${label}: evidence row must be an object`)
          continue
        }
        if (typeof evidence.label !== "string" || evidence.label.length === 0) errors.push(`${name}:${id}: invalid evidence label`)
        labels.add(`${evidence.label}:${evidence.start_line}:${evidence.end_line}`)
        if (!roles.has(evidence.role)) errors.push(`${name}:${id}:${evidence.label}: invalid role`)
        if (typeof evidence.source_path !== "string" || !evidence.source_path.startsWith(corpusPrefix) || !evidence.source_path.endsWith("/source.wikidot.txt")) errors.push(`${name}:${id}:${evidence.label}: invalid source path`)
        if (!Number.isInteger(evidence.start_line) || !Number.isInteger(evidence.end_line) || evidence.start_line < 1 || evidence.end_line < evidence.start_line) errors.push(`${name}:${id}:${evidence.label}: invalid line range`)
        if (!hex64.test(evidence.source_sha256 ?? "")) errors.push(`${name}:${id}:${evidence.label}: invalid source hash`)
        if (!Array.isArray(evidence.lines) || evidence.lines.length !== evidence.end_line - evidence.start_line + 1 || evidence.lines.some((line) => typeof line !== "string")) errors.push(`${name}:${id}:${evidence.label}: lines do not match the source range`)
      }
      const catalogSources = (catalogFeature.sources ?? []).map(sourceKey)
      const evidenceSources = feature.evidence.map(evidenceKey)
      if (!sameMultiset(catalogSources, evidenceSources)) errors.push(`${name}:${id}: evidence sources do not exactly cover the catalog source inventory`)
      if (typeof catalogFeature.specification !== "string") {
        errors.push(`${name}:${id}: catalog specification must be a string`)
      } else if (catalogFeature.specification.startsWith("conformance/")) {
        const [artifactPath, fragment] = catalogFeature.specification.split("#")
        if (artifactPath !== `conformance/${name}` || fragment !== id) errors.push(`${name}:${id}: catalog specification does not point at its evidence artifact row`)
      } else if (existsSync(new URL(catalogFeature.specification, spec))) {
        errors.push(`${name}:${id}: converted Markdown specification still exists`)
      }
    }
    const categories = new Set(artifact.features.map((feature) => feature?.category))
    for (const category of categories) {
      for (const catalogFeature of features.values()) {
        if (catalogFeature.category === category && !artifact.features.some((feature) => feature?.id === catalogFeature.id)) errors.push(`${name}: missing ${category} catalog feature ${catalogFeature.id}`)
      }
    }
  }
  return errors
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const errors = validateSpecificationCorpus()
  if (errors.length > 0) {
    for (const error of errors) console.error(`wikidot spec corpus: ${error}`)
    process.exit(1)
  }
  console.log("wikidot spec corpus: ok")
}
