#!/usr/bin/env node

import {execFile as execFileCallback} from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs/promises";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import {promisify} from "node:util";

import {runCliIfMain} from "../src/cli-entry.mjs";

const execFile = promisify(execFileCallback);
const DOCKER = "/usr/bin/docker";
const GIT = "/usr/bin/git";
const IMAGE_ID = /^sha256:[0-9a-f]{64}$/u;
const GIT_OBJECT = /^[0-9a-f]{40}$/u;
const SHA256_HEX = /^[0-9a-f]{64}$/u;

export const APPLICATION_IMAGE_ROLES = Object.freeze(["deepwell", "framerail", "wws"]);
export const RELABEL_REUSABLE_APPLICATION_ROLES = Object.freeze(["wws"]);
export const WWS_INPUT_PREFIXES = Object.freeze(["wws/", "install/prod/wws/", ".cargo/"]);
export const WWS_INPUT_FILES = Object.freeze(["rust-toolchain.toml"]);
export const CANDIDATE_IMAGE_REPOSITORY = "wikijump-promotion-candidate";

export function candidateImageTag(role, runId) {
  return `${CANDIDATE_IMAGE_REPOSITORY}:${role}-${runId}`;
}

export const PROMOTION_IMAGE_ROLES = Object.freeze([
  "cache",
  "caddy",
  "database",
  "deepwell",
  "files",
  "framerail",
  "wws",
]);

const BUILD_DEFINITIONS = Object.freeze({
  cache: {dockerfile: "Dockerfile", context: "install/local/valkey"},
  caddy: {dockerfile: "install/prod/caddy/Dockerfile", context: "."},
  database: {dockerfile: "install/local/postgres/Dockerfile", context: "."},
  deepwell: {dockerfile: "install/prod/deepwell/Dockerfile", context: ".", buildArgs: ["CARGO_PROFILE=standing"]},
  files: {dockerfile: "Dockerfile", context: "install/local/silo"},
  framerail: {
    dockerfile: "install/prod/framerail/Dockerfile",
    context: ".",
    buildArgs: ["FRAMERAIL_ENV=local", "FRAMERAIL_CSRF_CHECK_ORIGIN=true"],
  },
  wws: {dockerfile: "install/prod/wws/Dockerfile", context: "."},
});

function fail(message) {
  throw new Error(message);
}

async function writeJson(filePath, value) {
  await fs.mkdir(path.dirname(filePath), {recursive: true});
  await fs.writeFile(filePath, `${JSON.stringify(value, null, 2)}\n`, {mode: 0o600});
}

function ftmlRevision(lockContents) {
  const section = lockContents.match(/\[\[package\]\]\nname = "ftml"\n[\s\S]*?(?=\n\[\[package\]\]|$)/u)?.[0];
  const revision = section?.match(/^source = "[^"]+#([0-9a-f]{40})"$/mu)?.[1];
  if (!revision) fail("deepwell/Cargo.lock does not contain one exact FTML revision");
  return revision;
}

async function git(sourceRoot, ...args) {
  const {stdout} = await execFile(GIT, ["-C", sourceRoot, ...args], {
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  return stdout.trim();
}

export async function promotionSourceIdentity(sourceRoot) {
  const [status, untracked, commit, tree, lock] = await Promise.all([
    git(sourceRoot, "status", "--porcelain=v1", "--untracked-files=no"),
    git(sourceRoot, "ls-files", "--others", "--exclude-standard"),
    git(sourceRoot, "rev-parse", "HEAD^{commit}"),
    git(sourceRoot, "rev-parse", "HEAD^{tree}"),
    fs.readFile(path.join(sourceRoot, "deepwell", "Cargo.lock"), "utf8"),
  ]);
  if (status !== "") fail("promotion candidate tracked source must be clean");
  const buildInputPrefixes = [
    ".cargo/",
    "assets/",
    "deepwell/",
    "framerail/",
    "install/local/silo/",
    "install/local/postgres/",
    "install/local/valkey/",
    "install/prod/",
    "locales/",
    "wws/",
  ];
  const untrackedBuildInputs = untracked
    .split("\n")
    .filter(Boolean)
    .filter((entry) =>
      entry === "rust-toolchain.toml" || buildInputPrefixes.some((prefix) => entry.startsWith(prefix)),
    );
  if (untrackedBuildInputs.length > 0) {
    fail(`promotion candidate build inputs contain untracked files: ${untrackedBuildInputs.join(", ")}`);
  }
  if (!GIT_OBJECT.test(commit) || !GIT_OBJECT.test(tree)) fail("promotion candidate Git identity is invalid");
  return Object.freeze({wikijump_commit: commit, wikijump_tree: tree, ftml_sha: ftmlRevision(lock)});
}

export function promotionCargoBuildJobs(parallelism = os.availableParallelism()) {
  return String(Math.max(1, Math.floor(parallelism / 2)));
}

export function promotionImageBuildPlan(sourceRoot, {parallelism, rustBuildCount = 2} = {}) {
  const cargoJobs = rustBuildCount <= 1
    ? String(Math.max(1, parallelism ?? os.availableParallelism()))
    : promotionCargoBuildJobs(parallelism);
  return PROMOTION_IMAGE_ROLES.map((role) => {
    const definition = BUILD_DEFINITIONS[role];
    return Object.freeze({
      role,
      dockerfile: path.resolve(sourceRoot, definition.context, definition.dockerfile),
      context: path.resolve(sourceRoot, definition.context),
      build_args: Object.freeze([
        ...(definition.buildArgs ?? []),
        ...(role === "deepwell" || role === "wws" ? [`CARGO_BUILD_JOBS=${cargoJobs}`] : []),
      ]),
    });
  });
}

export const DEEPWELL_DEPENDENCY_IMAGE_REPOSITORY = "wikijump-deepwell-deps";
export const DEEPWELL_DEPENDENCY_INPUTS = Object.freeze([
  "deepwell/Cargo.toml",
  "deepwell/Cargo.lock",
  "deepwell/build.rs",
  "deepwell/relation-impl-derive/Cargo.toml",
  "install/prod/deepwell/Dockerfile",
]);

export const DEEPWELL_EMBEDDED_SEEDER_FILES = Object.freeze([
  "deepwell/seeder/_admin.ftml",
  "deepwell/seeder/admin-manage.ftml",
  "deepwell/seeder/join.ftml",
  "deepwell/seeder/list-all-pages.ftml",
  "deepwell/seeder/members.ftml",
  "deepwell/seeder/page-tags.ftml",
  "deepwell/seeder/platform-activity.ftml",
  "deepwell/seeder/platform-sites.ftml",
  "deepwell/seeder/recent-changes.ftml",
  "deepwell/seeder/roles.json",
  "deepwell/seeder/search-site.ftml",
  "deepwell/seeder/sidebar.ftml",
  "deepwell/seeder/template-start.ftml",
  "deepwell/seeder/topbar.ftml",
]);

const embeddedSeederFiles = new Set(DEEPWELL_EMBEDDED_SEEDER_FILES);
const DEEPWELL_BINARY_NONINPUT_FILES = new Set([
  "deepwell/.clippy.toml",
  "deepwell/.editorconfig",
  "deepwell/.env.example",
  "deepwell/.gitattributes",
  "deepwell/.gitignore",
  "deepwell/.rustfmt.toml",
  "deepwell/.tarpaulin.toml",
  "deepwell/README.md",
  "deepwell/config.example.toml",
]);
const DEEPWELL_BINARY_NONINPUT_PREFIXES = Object.freeze([
  "deepwell/.config/",
  "deepwell/importer/",
  "deepwell/migrations/",
  "deepwell/misc/",
  "deepwell/scripts/",
  "deepwell/tests/",
]);

export function deepwellBinaryInputPath(filePath) {
  if (filePath === "rust-toolchain.toml") return true;
  if (!filePath.startsWith("deepwell/")) return false;
  if (DEEPWELL_BINARY_NONINPUT_FILES.has(filePath)) return false;
  if (DEEPWELL_BINARY_NONINPUT_PREFIXES.some((prefix) => filePath.startsWith(prefix))) return false;
  if (filePath.startsWith("deepwell/seeder/")) return embeddedSeederFiles.has(filePath);
  if (filePath.startsWith("deepwell/relation-impl-derive/")) {
    return filePath === "deepwell/relation-impl-derive/Cargo.toml"
      || filePath === "deepwell/relation-impl-derive/build.rs"
      || filePath.startsWith("deepwell/relation-impl-derive/src/");
  }
  return true;
}

function parseGitTreeEntries(output) {
  return output.split("\0").filter(Boolean).map((record) => {
    const match = record.match(/^([0-7]{6}) (\S+) ([0-9a-f]{40})\t([\s\S]+)$/u);
    if (!match) fail("git tree output did not parse as recursive ls-tree entries");
    const [, mode, type, objectId, filePath] = match;
    return {mode, type, objectId, path: filePath};
  });
}

export function deepwellBinaryInputHash(entries) {
  const selected = entries
    .filter(({path: filePath}) => deepwellBinaryInputPath(filePath))
    .sort((left, right) => left.path === right.path ? 0 : left.path < right.path ? -1 : 1);
  if (selected.length === 0) fail("deepwell artifact key found no binary inputs");
  const hash = crypto.createHash("sha256");
  hash.update("wikijump-deepwell-binary-inputs-v1");
  for (const entry of selected) {
    if (!/^[0-7]{6}$/u.test(entry.mode) || !["blob", "commit"].includes(entry.type) || !GIT_OBJECT.test(entry.objectId) || typeof entry.path !== "string" || entry.path.includes("\0")) {
      fail("deepwell binary input entry is invalid");
    }
    hash.update("\0").update(entry.path);
    hash.update("\0").update(entry.mode);
    hash.update("\0").update(entry.type);
    hash.update("\0").update(entry.objectId);
  }
  return hash.digest("hex");
}

export async function deepwellBinaryInputIdentity(sourceRoot) {
  const output = await git(sourceRoot, "ls-tree", "-r", "-z", "HEAD", "--", "deepwell", "rust-toolchain.toml");
  return deepwellBinaryInputHash(parseGitTreeEntries(output));
}

export function deepwellLeafStageSource(dockerfile) {
  const marker = "\nFROM ${DEEPWELL_DEPS_IMAGE} AS rust";
  const start = dockerfile.indexOf(marker);
  if (start === -1) fail("deepwell Dockerfile does not contain the leaf rust stage boundary");
  const end = dockerfile.indexOf("\nFROM ", start + marker.length);
  if (end === -1) fail("deepwell Dockerfile does not contain a runtime stage after the leaf rust stage");
  return dockerfile.slice(start, end);
}

function sha256Hex(contents) {
  return crypto.createHash("sha256").update(contents).digest("hex");
}

export function deepwellDependencyImageTag(contents, cargoProfile) {
  const hash = crypto.createHash("sha256");
  hash.update(cargoProfile);
  for (const content of contents) hash.update("\0").update(content);
  return `${DEEPWELL_DEPENDENCY_IMAGE_REPOSITORY}:${hash.digest("hex").slice(0, 32)}`;
}

export function deepwellDependencyStageSource(dockerfile) {
  const marker = "\nFROM ${DEEPWELL_DEPS_IMAGE} AS rust";
  const index = dockerfile.indexOf(marker);
  if (index === -1) fail("deepwell Dockerfile does not contain the final rust stage boundary");
  return dockerfile.slice(0, index);
}

async function readDeepwellDependencyInputs(sourceRoot) {
  return Promise.all(DEEPWELL_DEPENDENCY_INPUTS.map(async (file) => {
    const contents = await fs.readFile(path.join(sourceRoot, file), "utf8");
    return file === "install/prod/deepwell/Dockerfile" ? deepwellDependencyStageSource(contents) : contents;
  }));
}

export function deepwellLeafArtifactKey({binaryInputHash, dependencyImageId, leafStageHash, cargoProfile}) {
  if (!SHA256_HEX.test(binaryInputHash)) fail("deepwell artifact key requires the binary input digest");
  if (!IMAGE_ID.test(dependencyImageId)) fail("deepwell artifact key requires the dependency image ID");
  if (!SHA256_HEX.test(leafStageHash)) fail("deepwell artifact key requires the leaf stage digest");
  const hash = crypto.createHash("sha256");
  hash.update("wikijump-deepwell-leaf-artifact-v2");
  hash.update("\0").update(cargoProfile);
  hash.update("\0").update(dependencyImageId);
  hash.update("\0").update(leafStageHash);
  hash.update("\0").update(binaryInputHash);
  return hash.digest("hex");
}

function promotionDeepwellArtifactCacheDir() {
  const cacheHome = process.env.XDG_CACHE_HOME || path.join(os.homedir(), ".cache");
  return path.join(cacheHome, "wikijump-promotion-deepwell-artifacts");
}

async function deepwellLeafArtifact(sourceRoot, cargoProfile, dependencyImageId) {
  const dockerfilePath = path.join(sourceRoot, "install/prod/deepwell/Dockerfile");
  const [binaryInputHash, dockerfile] = await Promise.all([
    deepwellBinaryInputIdentity(sourceRoot),
    fs.readFile(dockerfilePath, "utf8"),
  ]);
  const leafStageHash = sha256Hex(deepwellLeafStageSource(dockerfile));
  const key = deepwellLeafArtifactKey({binaryInputHash, dependencyImageId, leafStageHash, cargoProfile});
  const cacheDir = promotionDeepwellArtifactCacheDir();
  const binaryPath = path.join(cacheDir, key);
  const hit = await fs.stat(binaryPath).then((stat) => stat.isFile() && stat.size > 0, () => false);
  return {key, cacheDir, binaryPath, hit};
}

async function linkOrCopy(source, target) {
  try {
    await fs.link(source, target);
  } catch {
    await fs.copyFile(source, target);
  }
}

async function prepareDeepwellArtifactContext(temporary, artifact) {
  const contextDir = path.join(temporary, "deepwell-artifact-context");
  const artifactDir = path.join(contextDir, "artifact");
  await fs.mkdir(artifactDir, {recursive: true});
  if (artifact.hit) {
    await linkOrCopy(artifact.binaryPath, path.join(artifactDir, "deepwell"));
    await fs.writeFile(path.join(artifactDir, "key"), `${artifact.key}
`, {mode: 0o600});
  }
  return contextDir;
}

async function pruneDeepwellArtifactCache(cacheDir, keep = 8) {
  const entries = await fs.readdir(cacheDir, {withFileTypes: true}).catch(() => []);
  const artifacts = [];
  for (const entry of entries) {
    if (!entry.isFile() || entry.name.endsWith(".tmp")) continue;
    const filePath = path.join(cacheDir, entry.name);
    const stat = await fs.stat(filePath).catch(() => null);
    if (stat) artifacts.push({filePath, mtimeMs: stat.mtimeMs});
  }
  artifacts.sort((left, right) => right.mtimeMs - left.mtimeMs);
  await Promise.all(artifacts.slice(keep).map(({filePath}) => fs.rm(filePath, {force: true})));
}

async function storeDeepwellLeafArtifact(imageId, artifact) {
  const temporary = path.join(artifact.cacheDir, `.${artifact.key}.${process.pid}.tmp`);
  let container = null;
  await fs.mkdir(artifact.cacheDir, {recursive: true});
  try {
    const {stdout} = await execFile(DOCKER, ["container", "create", imageId], {encoding: "utf8", maxBuffer: 1024 * 1024});
    container = stdout.trim();
    await execFile(DOCKER, ["container", "cp", `${container}:/usr/local/bin/deepwell`, temporary], {maxBuffer: 1024 * 1024});
    const stat = await fs.stat(temporary);
    if (!stat.isFile() || stat.size < 1024 * 1024) fail("compiled deepwell artifact is unexpectedly small");
    await fs.chmod(temporary, 0o555);
    await fs.rename(temporary, artifact.binaryPath);
    await pruneDeepwellArtifactCache(artifact.cacheDir);
  } finally {
    if (container) await execFile(DOCKER, ["container", "rm", container], {maxBuffer: 1024 * 1024}).catch(() => {});
    await fs.rm(temporary, {force: true});
  }
}

function cargoProfileFromBuildArgs(buildArgs) {
  const value = buildArgs.find((arg) => arg.startsWith("CARGO_PROFILE="));
  return value ? value.slice("CARGO_PROFILE=".length) : "release";
}

async function dockerImagePresent(reference) {
  try {
    await execFile(DOCKER, ["image", "inspect", reference, "--format", "{{json .Id}}"], {maxBuffer: 1024 * 1024});
    return true;
  } catch {
    return false;
  }
}

async function dockerImageId(reference) {
  const {stdout} = await execFile(DOCKER, ["image", "inspect", reference, "--format", "{{.Id}}"], {
    encoding: "utf8",
    maxBuffer: 1024 * 1024,
  });
  const imageId = stdout.trim();
  if (!IMAGE_ID.test(imageId)) fail(`docker image ${reference} did not resolve to an immutable image ID`);
  return imageId;
}

async function tcpPortOpen(port, host) {
  return new Promise((resolve) => {
    const socket = net.connect(port, host);
    socket.setTimeout(500);
    socket.once("connect", () => { socket.end(); resolve(true); });
    socket.once("timeout", () => { socket.destroy(); resolve(false); });
    socket.once("error", () => resolve(false));
  });
}

async function resolveSccacheBinary() {
  if (process.env.SCCACHE_BINARY) return path.resolve(process.env.SCCACHE_BINARY);
  try {
    const {stdout} = await execFile("/usr/bin/which", ["sccache"], {encoding: "utf8", maxBuffer: 1024 * 1024});
    return stdout.trim().split("\n")[0];
  } catch {
    return null;
  }
}

const SCCACHE_PROMOTION_SERVER_PORT = 47226;
const SCCACHE_PROMOTION_MAX_FRAME_LENGTH = "1073741824";

function promotionSccacheCacheDir() {
  const cacheHome = process.env.XDG_CACHE_HOME || path.join(os.homedir(), ".cache");
  return path.join(cacheHome, "wikijump-promotion-sccache");
}

function sccacheServerEnv() {
  return {
    ...process.env,
    SCCACHE_SERVER_PORT: String(SCCACHE_PROMOTION_SERVER_PORT),
    SCCACHE_DIR: promotionSccacheCacheDir(),
    SCCACHE_MULTILEVEL_CHAIN: "disk",
    SCCACHE_MAX_FRAME_LENGTH: SCCACHE_PROMOTION_MAX_FRAME_LENGTH,
  };
}

async function promotionSccacheStats(binary) {
  try {
    const {stdout} = await execFile(binary, ["--show-stats", "--stats-format", "json"], {
      encoding: "utf8",
      env: sccacheServerEnv(),
      maxBuffer: 1024 * 1024,
    });
    return JSON.parse(stdout);
  } catch {
    return null;
  }
}

function isRawTransportSccache(stats) {
  return Array.isArray(stats?.stats?.multi_level)
    && stats.stats.multi_level.some((level) => typeof level?.name === "string" && level.name.includes("disk"));
}

function countCacheKinds(value) {
  return Object.values(value?.counts ?? {}).reduce((total, count) => total + count, 0);
}

export function sccacheStatsEvidence(stats) {
  if (!stats?.stats) return null;
  const inner = stats.stats;
  return {
    compile_requests: inner.compile_requests ?? 0,
    requests_executed: inner.requests_executed ?? 0,
    requests_not_cacheable: inner.requests_not_cacheable ?? 0,
    compilations: inner.compilations ?? 0,
    cache_hits: countCacheKinds(inner.cache_hits),
    cache_misses: countCacheKinds(inner.cache_misses),
    cache_read_errors: inner.cache_read_errors ?? 0,
    cache_write_errors: inner.cache_write_errors ?? 0,
    cache_writes: inner.cache_writes ?? 0,
    cache_size: stats.cache_size ?? null,
    multi_level: (inner.multi_level ?? []).map((level) => ({
      name: level.name,
      hits: level.hits ?? 0,
      misses: level.misses ?? 0,
      writes: level.writes ?? 0,
      write_failures: level.write_failures ?? 0,
    })),
    not_cached: inner.not_cached ?? {},
  };
}

export function sccacheStatsDelta(before, after) {
  if (!after) return null;
  const value = (stats, key) => stats?.[key] ?? 0;
  const levels = (stats, key) => (stats?.multi_level ?? []).reduce((total, level) => total + (level[key] ?? 0), 0);
  const keys = [
    "compile_requests",
    "requests_executed",
    "requests_not_cacheable",
    "compilations",
    "cache_hits",
    "cache_misses",
    "cache_read_errors",
    "cache_write_errors",
    "cache_writes",
  ];
  return {
    ...Object.fromEntries(keys.map((key) => [key, value(after, key) - value(before, key)])),
    multi_level_hits: levels(after, "hits") - levels(before, "hits"),
    multi_level_misses: levels(after, "misses") - levels(before, "misses"),
    multi_level_writes: levels(after, "writes") - levels(before, "writes"),
    multi_level_write_failures: levels(after, "write_failures") - levels(before, "write_failures"),
  };
}

async function ensureHostSccacheServer(binary) {
  if (await tcpPortOpen(SCCACHE_PROMOTION_SERVER_PORT, "127.0.0.1")) {
    try { await execFile(binary, ["--stop-server"], {env: sccacheServerEnv(), maxBuffer: 1024 * 1024}); } catch {}
    for (let attempt = 0; attempt < 20 && await tcpPortOpen(SCCACHE_PROMOTION_SERVER_PORT, "127.0.0.1"); attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (await tcpPortOpen(SCCACHE_PROMOTION_SERVER_PORT, "127.0.0.1")) return false;
  }
  try { await execFile(binary, ["--start-server"], {env: sccacheServerEnv(), maxBuffer: 1024 * 1024}); } catch {}
  for (let attempt = 0; attempt < 20; attempt += 1) {
    if (await tcpPortOpen(SCCACHE_PROMOTION_SERVER_PORT, "127.0.0.1")) {
      if (isRawTransportSccache(await promotionSccacheStats(binary))) return true;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return false;
}

async function dockerBridgeGateway() {
  const {stdout} = await execFile(DOCKER, ["network", "inspect", "bridge", "--format", "{{json .IPAM.Config}}"], {
    encoding: "utf8",
    maxBuffer: 1024 * 1024,
  });
  const configs = JSON.parse(stdout);
  return configs.find((entry) => entry.Gateway)?.Gateway ?? null;
}

async function startSccacheBridgeProxy() {
  const gateway = await dockerBridgeGateway();
  if (!gateway) return null;
  const sockets = new Set();
  const server = net.createServer((client) => {
    sockets.add(client);
    client.once("close", () => sockets.delete(client));
    const upstream = net.connect(SCCACHE_PROMOTION_SERVER_PORT, "127.0.0.1");
    client.pipe(upstream);
    upstream.pipe(client);
    client.once("error", () => upstream.destroy());
    upstream.once("error", () => client.destroy());
  });
  try {
    await new Promise((resolve, reject) => {
      server.once("error", reject);
      server.listen(0, gateway, resolve);
    });
  } catch {
    server.close();
    return null;
  }
  return {
    port: server.address().port,
    close: () => new Promise((resolve) => {
      for (const socket of sockets) socket.destroy();
      server.close(() => resolve());
    }),
  };
}

async function prepareSccacheBuildSupport(temporary) {
  const binary = await resolveSccacheBinary();
  const contextDir = path.join(temporary, "sccache-context");
  await fs.mkdir(contextDir, {recursive: true});
  const target = path.join(contextDir, "sccache");
  if (binary) await fs.copyFile(binary, target);
  else await fs.writeFile(target, "");
  await fs.chmod(target, 0o755);
  if (!binary || !(await ensureHostSccacheServer(binary))) return {binary, contextDir, port: null, close: null};
  const bridge = await startSccacheBridgeProxy();
  if (!bridge) return {binary, contextDir, port: null, close: null};
  return {binary, contextDir, port: bridge.port, close: bridge.close};
}

async function ensureDeepwellDependencyImage({dockerfile, context, build_args: buildArgs}, sccacheSupport) {
  const cargoProfile = cargoProfileFromBuildArgs(buildArgs);
  const contents = await readDeepwellDependencyInputs(context);
  const tag = deepwellDependencyImageTag(contents, cargoProfile);
  if (await dockerImagePresent(tag)) return tag;
  const args = [
    "build",
    "--target", "deepwell-deps",
    "--file", dockerfile,
    "--label", "com.rokurolize.wikijump.owner=promotion-dependency-cache",
    "--output", "type=image,compression=uncompressed",
    "--provenance=false",
    ...(sccacheSupport ? ["--build-context", `wikijump-sccache=${sccacheSupport.contextDir}`] : []),
    ...buildArgs.flatMap((value) => ["--build-arg", value]),
    ...(sccacheSupport?.port ? ["--build-arg", `SCCACHE_BRIDGE_PORT=${sccacheSupport.port}`] : []),
    "--tag", tag,
    context,
  ];
  await execFile(DOCKER, args, {maxBuffer: 64 * 1024 * 1024});
  if (!(await dockerImagePresent(tag))) fail(`deepwell dependency image ${tag} is not present after its build`);
  return tag;
}

async function dockerBuildImage({role, dockerfile, context, build_args: buildArgs}, sourceIdentity, {tag} = {}) {
  const temporary = await fs.mkdtemp(path.join(os.tmpdir(), `wikijump-candidate-${role}-`));
  const iidfile = path.join(temporary, "iid");
  let sccacheSupport = null;
  try {
    sccacheSupport = role === "deepwell" ? await prepareSccacheBuildSupport(temporary) : null;
    const sccacheBefore = sccacheSupport?.binary ? await promotionSccacheStats(sccacheSupport.binary) : null;
    const dependencyImage = role === "deepwell"
      ? await ensureDeepwellDependencyImage({dockerfile, context, build_args: buildArgs}, sccacheSupport)
      : null;
    const artifact = role === "deepwell" && dependencyImage
      ? await deepwellLeafArtifact(context, cargoProfileFromBuildArgs(buildArgs), await dockerImageId(dependencyImage))
      : null;
    const artifactContext = artifact ? await prepareDeepwellArtifactContext(temporary, artifact) : null;
    const effectiveBuildArgs = [
      ...buildArgs,
      ...(dependencyImage ? [`DEEPWELL_DEPS_IMAGE=${dependencyImage}`] : []),
      ...(artifact ? [`DEEPWELL_ARTIFACT_KEY=${artifact.key}`] : []),
      ...(sccacheSupport?.port ? [`SCCACHE_BRIDGE_PORT=${sccacheSupport.port}`] : []),
    ];
    const args = [
      "build",
      "--file", dockerfile,
      "--label", "com.rokurolize.wikijump.owner=promotion-candidate-build",
      "--label", `com.rokurolize.wikijump.sha=${sourceIdentity.wikijump_commit}`,
      "--label", `com.rokurolize.wikijump.tree=${sourceIdentity.wikijump_tree}`,
      "--label", `com.rokurolize.wikijump.ftml_sha=${sourceIdentity.ftml_sha}`,
      "--label", "com.rokurolize.wikijump.profile=production-build",
      "--output", "type=image,compression=uncompressed",
      "--provenance=false",
      ...(sccacheSupport ? ["--build-context", `wikijump-sccache=${sccacheSupport.contextDir}`] : []),
      ...(artifactContext ? ["--build-context", `deepwell-artifact=${artifactContext}`] : []),
      ...effectiveBuildArgs.flatMap((value) => ["--build-arg", value]),
      ...(role === "deepwell" || role === "framerail"
        ? ["--build-arg", `WIKIJUMP_GIT_COMMIT=${sourceIdentity.wikijump_commit}`]
        : []),
      ...(tag ? ["--tag", tag] : []),
      "--iidfile", iidfile,
      context,
    ];
    await execFile(DOCKER, args, {maxBuffer: 64 * 1024 * 1024});
    const imageId = (await fs.readFile(iidfile, "utf8")).trim();
    if (!IMAGE_ID.test(imageId)) fail(`candidate ${role} build did not produce an immutable image ID`);
    const {stdout} = await execFile(DOCKER, ["image", "inspect", imageId, "--format", "{{json .}}"], {
      encoding: "utf8",
      maxBuffer: 16 * 1024 * 1024,
    });
    const inspect = JSON.parse(stdout);
    if (inspect?.Os !== "linux" || inspect?.Architecture !== "amd64") {
      fail(`candidate ${role} image is not linux/amd64`);
    }
    let artifactStored = false;
    let artifactError = null;
    if (artifact && !artifact.hit) {
      try {
        await storeDeepwellLeafArtifact(imageId, artifact);
        artifactStored = true;
      } catch (error) {
        artifactError = error instanceof Error ? error.message : String(error);
      }
    }
    const sccacheAfter = sccacheSupport?.binary ? await promotionSccacheStats(sccacheSupport.binary) : null;
    const sccache = sccacheBefore || sccacheAfter
      ? {
        before: sccacheStatsEvidence(sccacheBefore),
        after: sccacheStatsEvidence(sccacheAfter),
        delta: sccacheStatsDelta(sccacheStatsEvidence(sccacheBefore), sccacheStatsEvidence(sccacheAfter)),
      }
      : null;
    return {
      image_id: imageId,
      os: "linux",
      architecture: "amd64",
      ...(sccache ? {sccache} : {}),
      ...(artifact ? {artifact: {key: artifact.key, hit: artifact.hit, stored: artifactStored, error: artifactError}} : {}),
    };
  } finally {
    if (typeof sccacheSupport?.close === "function") await sccacheSupport.close();
    await fs.rm(temporary, {recursive: true, force: true});
  }
}

async function inspectReusedImage(role, imageId) {
  if (!IMAGE_ID.test(imageId)) fail(`reused ${role} image is not an immutable image ID`);
  const {stdout} = await execFile(DOCKER, ["image", "inspect", imageId, "--format", "{{json .}}"], {
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  const inspect = JSON.parse(stdout);
  if (inspect?.Id !== imageId) fail(`reused ${role} image ${imageId} is not present`);
  if (inspect?.Os !== "linux" || inspect?.Architecture !== "amd64") fail(`reused ${role} image is not linux/amd64`);
  return {image_id: imageId, os: "linux", architecture: "amd64"};
}

export function relabelSourceImageTag(role, imageId) {
  if (!IMAGE_ID.test(imageId)) fail(`reused ${role} image is not an immutable image ID`);
  return `wikijump-promotion-relabel-source:${role}-${imageId.slice("sha256:".length)}`;
}

async function tagLocalImage(imageId, tag) {
  await execFile(DOCKER, ["image", "tag", imageId, tag], {maxBuffer: 16 * 1024 * 1024});
}

async function buildImageFromStandardInput(args, dockerfile) {
  await new Promise((resolve, reject) => {
    const child = execFileCallback(DOCKER, args, {maxBuffer: 16 * 1024 * 1024}, (error) => {
      if (error) reject(error);
      else resolve();
    });
    child.stdin.end(dockerfile);
  });
}

export async function relabelReusedImage(role, baseImageId, sourceIdentity, {
  tag,
  inspectImage = inspectReusedImage,
  tagImage = tagLocalImage,
  buildFromStandardInput = buildImageFromStandardInput,
} = {}) {
  await inspectImage(role, baseImageId);
  const sourceTag = relabelSourceImageTag(role, baseImageId);
  await tagImage(baseImageId, sourceTag);
  const temporary = await fs.mkdtemp(path.join(os.tmpdir(), `wikijump-candidate-relabel-${role}-`));
  const iidfile = path.join(temporary, "iid");
  try {
    const args = [
      "build",
      "--file", "-",
      "--label", "com.rokurolize.wikijump.owner=promotion-candidate-build",
      "--label", `com.rokurolize.wikijump.sha=${sourceIdentity.wikijump_commit}`,
      "--label", `com.rokurolize.wikijump.tree=${sourceIdentity.wikijump_tree}`,
      "--label", `com.rokurolize.wikijump.ftml_sha=${sourceIdentity.ftml_sha}`,
      "--label", "com.rokurolize.wikijump.profile=production-build",
      "--output", "type=image,compression=uncompressed",
      "--provenance=false",
      ...(tag ? ["--tag", tag] : []),
      "--iidfile", iidfile,
      temporary,
    ];
    await buildFromStandardInput(args, `FROM ${sourceTag}\n`);
    const imageId = (await fs.readFile(iidfile, "utf8")).trim();
    if (!IMAGE_ID.test(imageId)) fail(`relabelled ${role} image did not produce an immutable image ID`);
    const image = await inspectImage(role, imageId);
    return image;
  } finally {
    await fs.rm(temporary, {recursive: true, force: true});
  }
}

export async function standingRuntimeImages(runtimeHome, roles) {
  const environment = Object.fromEntries(
    (await fs.readFile(path.join(runtimeHome, ".env"), "utf8"))
      .split("\n")
      .filter((line) => line && !line.startsWith("#"))
      .map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1)]),
  );
  return Object.fromEntries(
    roles.map((role) => {
      const imageId = environment[`STANDING_${role.toUpperCase()}_IMAGE`];
      if (!IMAGE_ID.test(imageId ?? "")) fail(`standing runtime has no immutable ${role} image`);
      return [role, imageId];
    }),
  );
}

export async function standingInfrastructureImages(runtimeHome) {
  return standingRuntimeImages(
    runtimeHome,
    PROMOTION_IMAGE_ROLES.filter((role) => !APPLICATION_IMAGE_ROLES.includes(role)),
  );
}

export async function buildApplicationImages(sourceRoot, {buildImage = dockerBuildImage} = {}) {
  const sourceIdentity = await promotionSourceIdentity(sourceRoot);
  const plan = promotionImageBuildPlan(sourceRoot).filter(({role}) => APPLICATION_IMAGE_ROLES.includes(role));
  const images = await Promise.all(plan.map((entry) => buildImage(entry, sourceIdentity)));
  return Object.fromEntries(plan.map(({role}, index) => [role, images[index].image_id]));
}

export async function prepayDeepwellLeafArtifact({sourceRoot, sourceIdentity}) {
  const entry = promotionImageBuildPlan(sourceRoot).find(({role}) => role === "deepwell");
  const image = await dockerBuildImage(entry, sourceIdentity, {});
  return {
    image_id: image.image_id,
    artifact: image.artifact ?? null,
  };
}

export async function buildPromotionCandidateImages({
  sourceRoot,
  outputDir,
  runId,
  sourceIdentity,
  reuse = {},
  relabelReuse = {},
  buildImage = dockerBuildImage,
  reuseImage = inspectReusedImage,
  relabelImage = relabelReusedImage,
  verifyImage = buildImage === dockerBuildImage ? inspectReusedImage : null,
}) {
  const root = path.resolve(outputDir);
  try {
    await fs.lstat(root);
    fail(`promotion build output already exists: ${root}`);
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  if (typeof runId !== "string" || !/^[a-z0-9][a-z0-9-]{7,127}$/u.test(runId)) fail("promotion build run ID is invalid");
  for (const value of Object.values(sourceIdentity)) if (!GIT_OBJECT.test(value)) fail("promotion build source identity is invalid");

  const staging = await fs.mkdtemp(path.join(path.dirname(root), `.${path.basename(root)}.build-`));
  try {
    for (const role of Object.keys(reuse)) {
      if (APPLICATION_IMAGE_ROLES.includes(role) || !PROMOTION_IMAGE_ROLES.includes(role)) {
        fail(`only standing infrastructure images may be reused, not ${role}`);
      }
    }
    for (const role of Object.keys(relabelReuse)) {
      if (!RELABEL_REUSABLE_APPLICATION_ROLES.includes(role)) {
        fail(`only unchanged wws may be relabel-reused, not ${role}`);
      }
    }
    const rustBuildCount = relabelReuse.wws ? 1 : 2;
    const plan = promotionImageBuildPlan(sourceRoot, {rustBuildCount});
    const candidateTags = {};
    const results = await Promise.all(plan.map(async (entry) => {
      const reused = reuse[entry.role];
      const relabeled = relabelReuse[entry.role];
      if (reused) {
        return {entry, image: await reuseImage(entry.role, reused)};
      }
      const tag = candidateImageTag(entry.role, runId);
      candidateTags[entry.role] = tag;
      const image = await (relabeled
        ? relabelImage(entry.role, relabeled, sourceIdentity, {tag})
        : buildImage(entry, sourceIdentity, {tag}));
      return {entry, image};
    }));
    const finalImages = [];
    for (const {entry, image} of results) {
      if (!IMAGE_ID.test(image.image_id) || image.os !== "linux" || image.architecture !== "amd64") {
        fail(`candidate ${entry.role} image result is invalid`);
      }
      finalImages.push({role: entry.role, image_id: image.image_id, os: image.os, architecture: image.architecture});
    }
    if (new Set(finalImages.map(({image_id: imageId}) => imageId)).size !== finalImages.length) {
      fail("promotion build reuses an image ID across runtime roles");
    }
    if (verifyImage) {
      await Promise.all(finalImages.map(({role, image_id: imageId}) => verifyImage(role, imageId)));
    }
    await writeJson(path.join(staging, "images", "final-images.json"), finalImages);
    const sccacheEvidence = Object.fromEntries(results
      .filter(({image}) => image.sccache)
      .map(({entry, image}) => [entry.role, image.sccache]));
    if (Object.keys(sccacheEvidence).length > 0) {
      await writeJson(path.join(staging, "images", "sccache.json"), sccacheEvidence);
    }
    const artifactEvidence = Object.fromEntries(results
      .filter(({image}) => image.artifact)
      .map(({entry, image}) => [entry.role, image.artifact]));
    if (Object.keys(artifactEvidence).length > 0) {
      await writeJson(path.join(staging, "images", "deepwell-artifact.json"), artifactEvidence);
    }
    await fs.rename(staging, root);
    return Object.freeze({
      output_dir: root,
      run_id: runId,
      source: sourceIdentity,
      reused_application_roles: Object.freeze(Object.keys(relabelReuse).sort()),
      candidate_tags: Object.freeze(candidateTags),
      images: Object.freeze(Object.fromEntries(finalImages.map(({role, image_id: imageId}) => [role, imageId]))),
      ...(Object.keys(sccacheEvidence).length > 0 ? {sccache: Object.freeze(sccacheEvidence)} : {}),
      ...(Object.keys(artifactEvidence).length > 0 ? {artifact: Object.freeze(artifactEvidence)} : {}),
    });
  } catch (error) {
    await fs.rm(staging, {recursive: true, force: true});
    throw error;
  }
}

function parseArgs(argv) {
  const args = {};
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    const name = flag?.startsWith("--") ? flag.slice(2) : "";
    if (name === "prepay-deepwell-artifact") {
      if (Object.hasOwn(args, name)) fail(`unknown or duplicate option: ${flag}`);
      args[name] = true;
      continue;
    }
    const value = argv[index + 1];
    if (!["source-root", "output-dir", "run-id", "reuse-runtime-home", "relabel-reuse"].includes(name) || Object.hasOwn(args, name) || !value || value.startsWith("--")) fail(`unknown or duplicate option: ${flag}`);
    args[name] = value;
    index += 1;
  }
  if (!args["source-root"]) fail("--source-root is required");
  if (!args["prepay-deepwell-artifact"]) {
    for (const name of ["output-dir", "run-id"]) if (!args[name]) fail(`--${name} is required`);
  }
  return args;
}

export async function main(argv, {stdout = console.log} = {}) {
  const args = parseArgs(argv);
  const sourceRoot = path.resolve(args["source-root"]);
  const sourceIdentity = await promotionSourceIdentity(sourceRoot);
  if (args["prepay-deepwell-artifact"]) {
    const result = await prepayDeepwellLeafArtifact({sourceRoot, sourceIdentity});
    stdout(JSON.stringify(result));
    return 0;
  }
  const relabelRoles = args["relabel-reuse"]
    ? args["relabel-reuse"].split(",").map((r) => r.trim()).filter(Boolean)
    : [];
  if (relabelRoles.length > 0 && !args["reuse-runtime-home"]) {
    fail("--relabel-reuse requires --reuse-runtime-home");
  }
  const result = await buildPromotionCandidateImages({
    sourceRoot,
    outputDir: path.resolve(args["output-dir"]),
    runId: args["run-id"],
    sourceIdentity,
    reuse: args["reuse-runtime-home"]
      ? await standingInfrastructureImages(path.resolve(args["reuse-runtime-home"]))
      : {},
    relabelReuse: relabelRoles.length > 0
      ? await standingRuntimeImages(path.resolve(args["reuse-runtime-home"]), relabelRoles)
      : {},
  });
  if (await promotionSourceIdentity(sourceRoot).then((after) => JSON.stringify(after) !== JSON.stringify(sourceIdentity))) {
    fail("promotion candidate source identity changed during the build");
  }
  stdout(JSON.stringify(result));
  return 0;
}

await runCliIfMain(import.meta.url, main, {onError: (error) => { console.error(error?.stack ?? String(error)); return 1; }});
