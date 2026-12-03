import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {fileURLToPath} from "node:url";

import {
  APPLICATION_IMAGE_ROLES,
  CANDIDATE_IMAGE_REPOSITORY,
  PROMOTION_IMAGE_ROLES,
  buildPromotionCandidateImages,
  deepwellDependencyImageTag,
  deepwellDependencyStageSource,
  deepwellLeafArtifactKey,
  candidateImageTag,
  promotionCargoBuildJobs,
  promotionImageBuildPlan,
  promotionSourceIdentity,
  relabelReusedImage,
  relabelSourceImageTag,
  sccacheStatsDelta,
  sccacheStatsEvidence,
  standingInfrastructureImages,
} from "../scripts/build-promotion-candidate-images.mjs";

const repositoryRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../../..");

function git(root, ...args) {
  const result = spawnSync("git", ["-C", root, ...args], {encoding: "utf8"});
  assert.equal(result.status, 0, result.stderr);
  return result.stdout.trim();
}

async function createPromotionSourceFixture(t) {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "promotion-source-"));
  t.after(() => fs.rm(root, {recursive: true, force: true}));
  await fs.mkdir(path.join(root, "deepwell"), {recursive: true});
  await fs.copyFile(path.join(repositoryRoot, "deepwell/Cargo.lock"), path.join(root, "deepwell/Cargo.lock"));
  await fs.writeFile(path.join(root, "tracked.txt"), "tracked\n");
  git(root, "init", "--quiet");
  git(root, "config", "user.email", "promotion-source@example.invalid");
  git(root, "config", "user.name", "Promotion Source Test");
  git(root, "add", ".");
  git(root, "commit", "--quiet", "-m", "fixture");
  return root;
}

test("promotion candidate image build records all seven production runtime roles", async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "promotion-build-"));
  t.after(() => fs.rm(root, {recursive: true, force: true}));
  const sourceRoot = repositoryRoot;
  const outputDir = path.join(root, "sealed-build");
  const sourceIdentity = {
    wikijump_commit: "1".repeat(40),
    wikijump_tree: "2".repeat(40),
    ftml_sha: "3".repeat(40),
  };
  const roles = [];
  const sccache = {before: null, after: {cache_hits: 0, cache_misses: 1, cache_writes: 0}};
  const artifact = {key: "a".repeat(64), hit: true, stored: false, error: null};
  const result = await buildPromotionCandidateImages({
    sourceRoot,
    outputDir,
    runId: "candidate-build-20260818",
    sourceIdentity,
    buildImage: async (entry) => {
      roles.push(entry.role);
      return {
        image_id: `sha256:${String(roles.length).repeat(64)}`,
        os: "linux",
        architecture: "amd64",
        ...(entry.role === "deepwell" ? {sccache, artifact} : {}),
      };
    },
  });
  assert.deepEqual(roles, PROMOTION_IMAGE_ROLES);
  const images = JSON.parse(await fs.readFile(path.join(outputDir, "images", "final-images.json"), "utf8"));
  assert.deepEqual(images.map(({role}) => role), PROMOTION_IMAGE_ROLES);
  assert.equal(images.find(({role}) => role === "deepwell").sccache, undefined);
  const sccacheEvidence = JSON.parse(await fs.readFile(path.join(outputDir, "images", "sccache.json"), "utf8"));
  assert.deepEqual(sccacheEvidence.deepwell, sccache);
  assert.deepEqual(result.sccache.deepwell, sccache);
  const artifactEvidence = JSON.parse(await fs.readFile(path.join(outputDir, "images", "deepwell-artifact.json"), "utf8"));
  assert.deepEqual(artifactEvidence.deepwell, artifact);
  assert.deepEqual(result.artifact.deepwell, artifact);
});

test("a standing promotion builds only the application images, side by side, and reuses standing's others", async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "promotion-build-"));
  t.after(() => fs.rm(root, {recursive: true, force: true}));
  const reuse = {
    cache: `sha256:${"c".repeat(64)}`,
    caddy: `sha256:${"d".repeat(64)}`,
    database: `sha256:${"e".repeat(64)}`,
    files: `sha256:${"f".repeat(64)}`,
  };
  const started = [];
  let release;
  const allStarted = new Promise((resolve) => { release = resolve; });
  const result = await buildPromotionCandidateImages({
    sourceRoot: repositoryRoot,
    outputDir: path.join(root, "sealed-build"),
    runId: "standing-promotion-test",
    sourceIdentity: {wikijump_commit: "1".repeat(40), wikijump_tree: "2".repeat(40), ftml_sha: "3".repeat(40)},
    reuse,
    buildImage: async (entry) => {
      started.push(entry.role);
      if (started.length === APPLICATION_IMAGE_ROLES.length) release();
      await allStarted;
      return {image_id: `sha256:${String(started.indexOf(entry.role) + 1).repeat(64)}`, os: "linux", architecture: "amd64"};
    },
    reuseImage: async (role, imageId) => ({image_id: imageId, os: "linux", architecture: "amd64"}),
  });
  assert.deepEqual([...started].sort(), [...APPLICATION_IMAGE_ROLES].sort());
  for (const [role, imageId] of Object.entries(reuse)) assert.equal(result.images[role], imageId);
});

test("a promotion never reuses an application image", async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "promotion-build-"));
  t.after(() => fs.rm(root, {recursive: true, force: true}));
  await assert.rejects(
    buildPromotionCandidateImages({
      sourceRoot: repositoryRoot,
      outputDir: path.join(root, "sealed-build"),
      runId: "standing-promotion-test",
      sourceIdentity: {wikijump_commit: "1".repeat(40), wikijump_tree: "2".repeat(40), ftml_sha: "3".repeat(40)},
      reuse: {deepwell: `sha256:${"a".repeat(64)}`},
      buildImage: async () => assert.fail("nothing may build"),
    }),
    /only standing infrastructure images may be reused, not deepwell/u,
  );
});

test("standing infrastructure images come from the runtime home environment", async (t) => {
  const home = await fs.mkdtemp(path.join(os.tmpdir(), "standing-home-"));
  t.after(() => fs.rm(home, {recursive: true, force: true}));
  const id = (character) => `sha256:${character.repeat(64)}`;
  await fs.writeFile(path.join(home, ".env"), [
    `STANDING_CACHE_IMAGE=${id("1")}`,
    `STANDING_CADDY_IMAGE=${id("2")}`,
    `STANDING_DATABASE_IMAGE=${id("3")}`,
    `STANDING_FILES_IMAGE=${id("4")}`,
    `STANDING_DEEPWELL_IMAGE=${id("5")}`,
    "DEEPWELL_RPC_TOKEN=secret",
    "",
  ].join("\n"));
  assert.deepEqual(await standingInfrastructureImages(home), {
    cache: id("1"), caddy: id("2"), database: id("3"), files: id("4"),
  });
  await fs.writeFile(path.join(home, ".env"), `STANDING_CACHE_IMAGE=${id("1")}\n`);
  await assert.rejects(standingInfrastructureImages(home), /standing runtime has no immutable caddy image/u);
});

test("promotion image plan uses production application images and a candidate-seed-capable Deepwell image", async () => {
  const plan = promotionImageBuildPlan(repositoryRoot);
  assert.deepEqual(plan.map(({role}) => role), PROMOTION_IMAGE_ROLES);
  assert.match(plan.find(({role}) => role === "deepwell").dockerfile, /install\/prod\/deepwell\/Dockerfile$/u);
  assert.deepEqual(plan.find(({role}) => role === "framerail").build_args, ["FRAMERAIL_ENV=local", "FRAMERAIL_CSRF_CHECK_ORIGIN=true"]);
  assert.deepEqual(plan.find(({role}) => role === "deepwell").build_args, ["CARGO_PROFILE=standing", `CARGO_BUILD_JOBS=${promotionCargoBuildJobs()}`]);
  assert.deepEqual(plan.find(({role}) => role === "wws").build_args, [`CARGO_BUILD_JOBS=${promotionCargoBuildJobs()}`]);
  const deepwellDockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/deepwell/Dockerfile"), "utf8");
  assert.match(deepwellDockerfile, /COPY \.\/deepwell\/seeder \/opt\/deepwell\/seeder/u);
});

test("promotion Rust image builds split host width instead of multiplying it", () => {
  assert.equal(promotionCargoBuildJobs(16), "8");
  assert.equal(promotionCargoBuildJobs(4), "2");
  assert.equal(promotionCargoBuildJobs(1), "1");
  const plan = promotionImageBuildPlan(repositoryRoot, {parallelism: 16});
  assert.deepEqual(plan.find(({role}) => role === "deepwell").build_args, ["CARGO_PROFILE=standing", "CARGO_BUILD_JOBS=8"]);
  assert.deepEqual(plan.find(({role}) => role === "wws").build_args, ["CARGO_BUILD_JOBS=8"]);
  assert.deepEqual(plan.find(({role}) => role === "framerail").build_args, ["FRAMERAIL_ENV=local", "FRAMERAIL_CSRF_CHECK_ORIGIN=true"]);
});

test("promotion source identity ignores unrelated operator overlays but rejects build-input dirt", async (t) => {
  const sourceRoot = await createPromotionSourceFixture(t);
  await fs.writeFile(path.join(sourceRoot, "operator-overlay.txt"), "untracked operator state\n");
  const identity = await promotionSourceIdentity(sourceRoot);
  assert.match(identity.wikijump_commit, /^[0-9a-f]{40}$/u);
  assert.match(identity.wikijump_tree, /^[0-9a-f]{40}$/u);
  assert.match(identity.ftml_sha, /^[0-9a-f]{40}$/u);

  await fs.writeFile(path.join(sourceRoot, "deepwell/untracked.rs"), "// build input dirt\n");
  await assert.rejects(
    promotionSourceIdentity(sourceRoot),
    /promotion candidate build inputs contain untracked files: deepwell\/untracked\.rs/u,
  );
  await fs.rm(path.join(sourceRoot, "deepwell/untracked.rs"));

  await fs.appendFile(path.join(sourceRoot, "tracked.txt"), "dirty\n");
  await assert.rejects(
    promotionSourceIdentity(sourceRoot),
    /promotion candidate tracked source must be clean/u,
  );
});

test("the framerail image build does not repeat dependency verification", async () => {
  const framerailDockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/framerail/Dockerfile"), "utf8");
  assert.match(framerailDockerfile, /^\s+PNPM_CONFIG_VERIFY_DEPS_BEFORE_RUN=false pnpm build\b/mu);
});

test("the framerail runtime image assembles cacheable build artifacts without prune whiteouts", async () => {
  const dockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/framerail/Dockerfile"), "utf8");
  assert.match(dockerfile, /pnpm install --frozen-lockfile --prod/u);
  assert.match(dockerfile, /^COPY --from=build \/out\/client-static \.\/build\/client$/mu);
  assert.match(dockerfile, /^COPY --from=build \/out\/server \.\/build\/server$/mu);
  assert.match(dockerfile, /^COPY framerail\/src\/lib \.\/src\/lib$/mu);
  assert.ok(!dockerfile.includes("pnpm prune --prod"));
  assert.ok(!dockerfile.includes("rm -rf tests/"));
});

test("promotion Dockerfiles defer commit-specific layers until after application builds", async () => {
  const framerailDockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/framerail/Dockerfile"), "utf8");
  const pnpmInstallIndex = framerailDockerfile.search(/^\s+pnpm install --frozen-lockfile/mu);
  const copyStaticIndex = framerailDockerfile.search(/^COPY framerail\/static \.\/static$/mu);
  const copyFramerailIndex = framerailDockerfile.search(/^COPY --exclude=static framerail\/ \.\/$/mu);
  const gitCommitArgIndex = framerailDockerfile.search(/^ARG WIKIJUMP_GIT_COMMIT=/mu);
  const pnpmBuildIndex = framerailDockerfile.indexOf("PNPM_CONFIG_VERIFY_DEPS_BEFORE_RUN=false pnpm build");
  assert.ok(pnpmInstallIndex !== -1 && copyStaticIndex !== -1 && copyFramerailIndex !== -1 && gitCommitArgIndex !== -1 && pnpmBuildIndex !== -1);
  assert.ok(pnpmInstallIndex < copyStaticIndex);
  assert.ok(copyStaticIndex < copyFramerailIndex);
  assert.ok(copyFramerailIndex < pnpmBuildIndex);
  assert.ok(pnpmBuildIndex < gitCommitArgIndex);

  const deepwellDockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/deepwell/Dockerfile"), "utf8");
  const copySqlxIndex = deepwellDockerfile.indexOf("COPY --from=rust /tmp/sqlx-root/bin/sqlx /usr/local/bin/sqlx");
  const copyLocalesIndex = deepwellDockerfile.indexOf("COPY ./locales/fluent /opt/locales/fluent");
  const copyDeepwellIndex = deepwellDockerfile.indexOf("COPY --from=rust /out/deepwell /usr/local/bin/deepwell");
  const deepwellGitCommitArgIndex = deepwellDockerfile.search(/^ARG WIKIJUMP_GIT_COMMIT=/mu);
  assert.ok(copySqlxIndex !== -1 && copyLocalesIndex !== -1 && copyDeepwellIndex !== -1 && deepwellGitCommitArgIndex !== -1);
  assert.ok(copySqlxIndex < copyLocalesIndex);
  assert.ok(copyLocalesIndex < copyDeepwellIndex);
  assert.ok(copyDeepwellIndex < deepwellGitCommitArgIndex);
  assert.match(deepwellDockerfile, /date -u '\+%Y-%m-%dT%H:%M:%SZ' > \/etc\/wikijump-build-time/u);
  assert.match(deepwellDockerfile, /printf '%s' "\$\{CARGO_BUILD_JOBS:-\$\(nproc\)\}" > \/etc\/wikijump-build-jobs/u);
});

test("single-rust-image build uses full host width while dual-rust-image build splits it", () => {
  const fullPlan = promotionImageBuildPlan(repositoryRoot, {parallelism: 16, rustBuildCount: 1});
  assert.ok(fullPlan.find((e) => e.role === "deepwell").build_args.includes("CARGO_BUILD_JOBS=16"));
  const splitPlan = promotionImageBuildPlan(repositoryRoot, {parallelism: 16, rustBuildCount: 2});
  assert.ok(splitPlan.find((e) => e.role === "deepwell").build_args.includes("CARGO_BUILD_JOBS=8"));
});

test("relabelReuse reuses unchanged wws without rebuilding while rejecting deepwell or framerail", async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "promotion-relabel-"));
  t.after(() => fs.rm(root, {recursive: true, force: true}));
  const sourceRoot = repositoryRoot;
  const outputDir = path.join(root, "out");
  const standingWws = `sha256:${"e".repeat(64)}`;
  const relabeledWws = `sha256:${"f".repeat(64)}`;
  const builtRoles = [];
  const relabeledRoles = [];
  let deepwellJobs = null;

  const result = await buildPromotionCandidateImages({
    sourceRoot,
    outputDir,
    runId: "promotion-relabel-1",
    sourceIdentity: {wikijump_commit: "a".repeat(40), wikijump_tree: "b".repeat(40), ftml_sha: "c".repeat(40)},
    relabelReuse: {wws: standingWws},
    buildImage: async (entry) => {
      builtRoles.push(entry.role);
      if (entry.role === "deepwell") {
        deepwellJobs = entry.build_args.find((a) => a.startsWith("CARGO_BUILD_JOBS="));
      }
      return {
        image_id: `sha256:${String(builtRoles.length).repeat(64)}`,
        os: "linux",
        architecture: "amd64",
      };
    },
    relabelImage: async (role, baseId) => {
      relabeledRoles.push([role, baseId]);
      return {image_id: relabeledWws, os: "linux", architecture: "amd64"};
    },
  });

  assert.ok(!builtRoles.includes("wws"));
  assert.deepEqual(relabeledRoles, [["wws", standingWws]]);
  assert.deepEqual(result.reused_application_roles, ["wws"]);
  assert.equal(result.images.wws, relabeledWws);
  assert.equal(deepwellJobs, `CARGO_BUILD_JOBS=${os.availableParallelism()}`);

  await assert.rejects(
    buildPromotionCandidateImages({
      sourceRoot,
      outputDir: `${outputDir}-bad`,
      runId: "promotion-relabel-bad",
      sourceIdentity: {wikijump_commit: "a".repeat(40), wikijump_tree: "b".repeat(40), ftml_sha: "c".repeat(40)},
      relabelReuse: {deepwell: standingWws},
    }),
    /only unchanged wws may be relabel-reused/u,
  );
});

test("relabel builds through a local source tag instead of a bare image digest", async () => {
  const baseImageId = `sha256:${"a".repeat(64)}`;
  const outputImageId = `sha256:${"b".repeat(64)}`;
  const candidateTag = candidateImageTag("wws", "relabel-local-1");
  const sourceTag = relabelSourceImageTag("wws", baseImageId);
  const operations = [];
  assert.equal(sourceTag, `wikijump-promotion-relabel-source:wws-${"a".repeat(64)}`);

  const result = await relabelReusedImage("wws", baseImageId, {
    wikijump_commit: "1".repeat(40),
    wikijump_tree: "2".repeat(40),
    ftml_sha: "3".repeat(40),
  }, {
    tag: candidateTag,
    inspectImage: async (role, imageId) => {
      operations.push(["inspect", role, imageId]);
      return {image_id: imageId, os: "linux", architecture: "amd64"};
    },
    tagImage: async (imageId, tag) => {
      operations.push(["tag", imageId, tag]);
    },
    buildFromStandardInput: async (args, dockerfile) => {
      operations.push(["build", args, dockerfile]);
      await fs.writeFile(args[args.indexOf("--iidfile") + 1], `${outputImageId}\n`);
    },
  });

  assert.equal(result.image_id, outputImageId);
  assert.deepEqual(operations.map(([operation]) => operation), ["inspect", "tag", "build", "inspect"]);
  assert.deepEqual(operations[0], ["inspect", "wws", baseImageId]);
  assert.deepEqual(operations[1], ["tag", baseImageId, sourceTag]);
  assert.deepEqual(operations[3], ["inspect", "wws", outputImageId]);
  const [, args, dockerfile] = operations[2];
  const outputTags = [];
  for (let index = 0; index < args.length; index += 1) {
    if (args[index] === "--tag") outputTags.push(args[index + 1]);
  }
  assert.deepEqual(outputTags, [candidateTag]);
  assert.ok(args.includes("type=image,compression=uncompressed"));
  assert.ok(args.includes("--provenance=false"));
  assert.ok(!outputTags.includes(sourceTag));
  assert.equal(dockerfile, `FROM ${sourceTag}\n`);
  assert.ok(!dockerfile.includes(baseImageId));
});

test("candidate build tags built and relabeled images and verifies all final digests before returning", async (t) => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "promotion-pin-"));
  t.after(() => fs.rm(root, {recursive: true, force: true}));
  const outputDir = path.join(root, "out");
  const runId = "promotion-pin-1234";
  assert.equal(candidateImageTag("framerail", runId), `${CANDIDATE_IMAGE_REPOSITORY}:framerail-${runId}`);

  const reuse = {
    cache: `sha256:${"1".repeat(64)}`,
    caddy: `sha256:${"2".repeat(64)}`,
    database: `sha256:${"3".repeat(64)}`,
    files: `sha256:${"4".repeat(64)}`,
  };
  const standingWws = `sha256:${"5".repeat(64)}`;
  const passedTags = {};
  const verified = [];

  const result = await buildPromotionCandidateImages({
    sourceRoot: repositoryRoot,
    outputDir,
    runId,
    sourceIdentity: {wikijump_commit: "a".repeat(40), wikijump_tree: "b".repeat(40), ftml_sha: "c".repeat(40)},
    reuse,
    relabelReuse: {wws: standingWws},
    reuseImage: async (role, imageId) => ({image_id: imageId, os: "linux", architecture: "amd64"}),
    relabelImage: async (role, _baseId, _id, {tag}) => {
      passedTags[role] = tag;
      return {image_id: `sha256:${"6".repeat(64)}`, os: "linux", architecture: "amd64"};
    },
    buildImage: async (entry, _id, {tag}) => {
      passedTags[entry.role] = tag;
      const char = entry.role === "deepwell" ? "7" : "8";
      return {image_id: `sha256:${char.repeat(64)}`, os: "linux", architecture: "amd64"};
    },
    verifyImage: async (role, imageId) => {
      verified.push([role, imageId]);
    },
  });

  assert.deepEqual(passedTags, {
    deepwell: candidateImageTag("deepwell", runId),
    framerail: candidateImageTag("framerail", runId),
    wws: candidateImageTag("wws", runId),
  });
  assert.deepEqual(result.candidate_tags, passedTags);
  assert.equal(verified.length, PROMOTION_IMAGE_ROLES.length);

  const missingDir = path.join(root, "out-missing");
  await assert.rejects(
    buildPromotionCandidateImages({
      sourceRoot: repositoryRoot,
      outputDir: missingDir,
      runId: "promotion-pin-fail",
      sourceIdentity: {wikijump_commit: "a".repeat(40), wikijump_tree: "b".repeat(40), ftml_sha: "c".repeat(40)},
      reuse,
      reuseImage: async (role, imageId) => ({image_id: imageId, os: "linux", architecture: "amd64"}),
      buildImage: async (entry) => ({
        image_id: `sha256:${({deepwell: "a", framerail: "b", wws: "c"}[entry.role]).repeat(64)}`,
        os: "linux",
        architecture: "amd64",
      }),
      verifyImage: async (role) => {
        if (role === "framerail") throw new Error("No such image");
      },
    }),
    /No such image/u,
  );
  await assert.rejects(fs.lstat(missingDir), {code: "ENOENT"});
});

test("deepwell dependency cache identity covers dependency inputs and profile", () => {
  const base = deepwellDependencyImageTag(["toml", "lock", "build", "relation", "dockerfile"], "standing");
  assert.match(base, /^wikijump-deepwell-deps:[0-9a-f]{32}$/u);
  assert.equal(base, deepwellDependencyImageTag(["toml", "lock", "build", "relation", "dockerfile"], "standing"));
  assert.notEqual(base, deepwellDependencyImageTag(["toml", "lock2", "build", "relation", "dockerfile"], "standing"));
  assert.notEqual(base, deepwellDependencyImageTag(["toml", "lock", "build", "relation", "dockerfile"], "release"));
});

test("the deepwell image bakes dependency artifacts into a reusable builder stage", async () => {
  const dockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/deepwell/Dockerfile"), "utf8");
  assert.match(dockerfile, /^FROM rust-base AS wikijump-sccache$/mu);
  assert.match(dockerfile, /^RUN cp \/bin\/true \/sccache$/mu);
  assert.match(dockerfile, /^FROM rust-base AS deepwell-deps$/mu);
  assert.match(dockerfile, /^ARG DEEPWELL_DEPS_IMAGE=rust-base$/mu);
  assert.match(dockerfile, /^FROM \$\{DEEPWELL_DEPS_IMAGE\} AS rust$/mu);
  assert.match(dockerfile, /^COPY \.\/deepwell\/Cargo\.toml \.\/deepwell\/Cargo\.lock \.\/deepwell\/build\.rs \.\/$/mu);
  assert.match(dockerfile, /cargo build --profile "\$\{CARGO_PROFILE\}" --locked --bin deepwell/u);
  assert.ok(!dockerfile.includes("id=deepwell-target"));
  assert.match(dockerfile, /SCCACHE_CLIENT_SIDE=1/u);
  assert.match(dockerfile, /CARGO_INCREMENTAL=0 BUILT_OVERRIDE_deepwell_BUILT_TIME_UTC="Thu, 01 Jan 1970 00:00:00 GMT" BUILT_OVERRIDE_deepwell_NUM_JOBS=1 RUSTFLAGS/u);
  assert.match(dockerfile, /cp -al \/usr\/local\/rustup\/toolchains\/nightly-2026-11-30-x86_64-unknown-linux-gnu \/home\/roku\/.rustup\/toolchains\//u);
  assert.match(dockerfile, /RUSTC=\/home\/roku\/.rustup\/toolchains\/nightly-2026-11-30-x86_64-unknown-linux-gnu\/bin\/rustc/u);
  assert.match(dockerfile, /CARGO_HOME=\/home\/roku\/.cargo/u);
  assert.match(dockerfile, /target=\/home\/roku\/.cargo\/registry,sharing=locked/u);
  const depsIndex = dockerfile.indexOf("FROM rust-base AS deepwell-deps");
  const depsCargoIndex = dockerfile.indexOf("cargo build --profile", depsIndex);
  const depsRegistryMountIndex = dockerfile.indexOf("--mount=type=cache,target=/home/roku/.cargo/registry", depsIndex);
  const sourceIndex = dockerfile.indexOf("COPY ./deepwell /src/deepwell");
  assert.ok(depsIndex !== -1 && sourceIndex !== -1 && depsIndex < sourceIndex);
  assert.ok(depsRegistryMountIndex !== -1 && depsRegistryMountIndex < depsCargoIndex);
  const finalCargoCleanIndex = dockerfile.indexOf("cargo clean --profile", sourceIndex);
  const finalCargoBuildIndex = dockerfile.indexOf("cargo build --profile", sourceIndex);
  assert.ok(finalCargoCleanIndex !== -1 && finalCargoCleanIndex < finalCargoBuildIndex);
});

test("deepwell leaf artifact identity covers source tree dependency image and profile", () => {
  const base = deepwellLeafArtifactKey({
    deepwellTree: "1".repeat(40),
    dependencyImageId: `sha256:${"a".repeat(64)}`,
    dockerfileBlob: "3".repeat(40),
    cargoProfile: "standing",
  });
  assert.match(base, /^[0-9a-f]{64}$/u);
  assert.equal(base, deepwellLeafArtifactKey({
    deepwellTree: "1".repeat(40),
    dependencyImageId: `sha256:${"a".repeat(64)}`,
    dockerfileBlob: "3".repeat(40),
    cargoProfile: "standing",
  }));
  assert.notEqual(base, deepwellLeafArtifactKey({
    deepwellTree: "2".repeat(40),
    dependencyImageId: `sha256:${"a".repeat(64)}`,
    dockerfileBlob: "3".repeat(40),
    cargoProfile: "standing",
  }));
  assert.notEqual(base, deepwellLeafArtifactKey({
    deepwellTree: "1".repeat(40),
    dependencyImageId: `sha256:${"b".repeat(64)}`,
    dockerfileBlob: "3".repeat(40),
    cargoProfile: "standing",
  }));
  assert.notEqual(base, deepwellLeafArtifactKey({
    deepwellTree: "1".repeat(40),
    dependencyImageId: `sha256:${"a".repeat(64)}`,
    dockerfileBlob: "4".repeat(40),
    cargoProfile: "standing",
  }));
  assert.notEqual(base, deepwellLeafArtifactKey({
    deepwellTree: "1".repeat(40),
    dependencyImageId: `sha256:${"a".repeat(64)}`,
    dockerfileBlob: "3".repeat(40),
    cargoProfile: "release",
  }));
});

test("the deepwell image verifies keyed prebuilt artifacts before using them", async () => {
  const dockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/deepwell/Dockerfile"), "utf8");
  assert.match(dockerfile, /^FROM debian:trixie-slim@sha256:ab3b3c8c5159eebfca4376430132d53c4d425f869c765ecbe47177a030da575d AS deepwell-artifact$/mu);
  assert.match(dockerfile, /^COPY --from=deepwell-artifact \/artifact \/prebuilt-artifact$/mu);
  assert.match(dockerfile, /^ARG DEEPWELL_ARTIFACT_KEY=$/mu);
  assert.match(dockerfile, /deepwell artifact key mismatch/u);
  assert.match(dockerfile, /install -D \/prebuilt-artifact\/deepwell \/out\/deepwell/u);
  const artifactIndex = dockerfile.indexOf("if [ -f /prebuilt-artifact/deepwell ]");
  const cleanIndex = dockerfile.indexOf("cargo clean --profile", artifactIndex);
  assert.ok(artifactIndex !== -1 && cleanIndex !== -1 && artifactIndex < cleanIndex);
});

test("the promotion builder supplies and records keyed deepwell artifacts", async () => {
  const script = await fs.readFile(path.join(repositoryRoot, "install/local/wikidot-verification/scripts/build-promotion-candidate-images.mjs"), "utf8");
  assert.match(script, /deepwellLeafArtifactKey/u);
  assert.match(script, /rev-parse", "HEAD:deepwell/u);
  assert.match(script, /prepareDeepwellArtifactContext/u);
  assert.match(script, /--build-context", `deepwell-artifact=/u);
  assert.match(script, /DEEPWELL_ARTIFACT_KEY=\$\{artifact\.key\}/u);
  assert.match(script, /storeDeepwellLeafArtifact/u);
  assert.match(script, /deepwell-artifact\.json/u);
});

test("deepwell dependency identity ignores final-stage-only Dockerfile changes", async () => {
  const dockerfile = await fs.readFile(path.join(repositoryRoot, "install/prod/deepwell/Dockerfile"), "utf8");
  const finalStageMarker = "\nFROM ${DEEPWELL_DEPS_IMAGE} AS rust";
  const finalStageIndex = dockerfile.indexOf(finalStageMarker);
  const finalStageChange = `${dockerfile.slice(0, finalStageIndex)}${finalStageMarker}\n# changed final stage${dockerfile.slice(finalStageIndex + finalStageMarker.length)}`;
  assert.equal(deepwellDependencyStageSource(dockerfile), deepwellDependencyStageSource(finalStageChange));
  assert.notEqual(deepwellDependencyStageSource(dockerfile), deepwellDependencyStageSource(dockerfile.replace("cargo build --profile", "cargo build --verbose --profile")));
});

test("sccache evidence summarizes counters and per-run deltas", () => {
  const before = sccacheStatsEvidence({
    cache_size: 100,
    stats: {
      compile_requests: 2,
      requests_executed: 1,
      requests_not_cacheable: 1,
      compilations: 1,
      cache_hits: {counts: {Rust: 1}},
      cache_misses: {counts: {Rust: 1}},
      cache_read_errors: 0,
      cache_write_errors: 0,
      cache_writes: 1,
      multi_level: [{name: "L0 (disk)", hits: 1, misses: 1, writes: 1, write_failures: 0}],
      not_cached: {"crate-type (bin)": 1},
    },
  });
  const after = sccacheStatsEvidence({
    cache_size: 200,
    stats: {
      compile_requests: 5,
      requests_executed: 4,
      requests_not_cacheable: 3,
      compilations: 2,
      cache_hits: {counts: {Rust: 3, "C/C++": 1}},
      cache_misses: {counts: {Rust: 1}},
      cache_read_errors: 0,
      cache_write_errors: 1,
      cache_writes: 2,
      multi_level: [{name: "L0 (disk)", hits: 4, misses: 2, writes: 2, write_failures: 1}],
      not_cached: {"crate-type (bin)": 2},
    },
  });
  assert.equal(after.cache_hits, 4);
  assert.equal(after.cache_size, 200);
  assert.deepEqual(sccacheStatsDelta(before, after), {
    compile_requests: 3,
    requests_executed: 3,
    requests_not_cacheable: 2,
    compilations: 1,
    cache_hits: 3,
    cache_misses: 0,
    cache_read_errors: 0,
    cache_write_errors: 1,
    cache_writes: 1,
    multi_level_hits: 3,
    multi_level_misses: 1,
    multi_level_writes: 1,
    multi_level_write_failures: 1,
  });
});

test("promotion sccache evidence captures before and after daemon accounting", async () => {
  const script = await fs.readFile(path.join(repositoryRoot, "install/local/wikidot-verification/scripts/build-promotion-candidate-images.mjs"), "utf8");
  assert.match(script, /sccacheStatsEvidence/u);
  assert.match(script, /promotionSccacheStats\(sccacheSupport\.binary\)/u);
  assert.match(script, /cache_read_errors/u);
  assert.match(script, /cache_write_errors/u);
  assert.match(script, /multi_level/u);
  assert.match(script, /sccacheStatsDelta/u);
  assert.match(script, /multi_level_write_failures/u);
  assert.match(script, /sccacheEvidence/u);
  assert.match(script, /sccache\.json/u);
});

test("the promotion builder wires the host sccache client context and bridge into deepwell builds", async () => {
  const script = await fs.readFile(path.join(repositoryRoot, "install/local/wikidot-verification/scripts/build-promotion-candidate-images.mjs"), "utf8");
  assert.match(script, /--build-context", `wikijump-sccache=/u);
  assert.match(script, /SCCACHE_BRIDGE_PORT=\$\{sccacheSupport\.port\}/u);
  assert.match(script, /ensureHostSccacheServer/u);
  assert.match(script, /startSccacheBridgeProxy/u);
});

test("the promotion sccache daemon uses raw-object transport instead of unusable host paths", async () => {
  const script = await fs.readFile(path.join(repositoryRoot, "install/local/wikidot-verification/scripts/build-promotion-candidate-images.mjs"), "utf8");
  assert.match(script, /SCCACHE_PROMOTION_SERVER_PORT = 47226/u);
  assert.match(script, /SCCACHE_SERVER_PORT: String\(SCCACHE_PROMOTION_SERVER_PORT\)/u);
  assert.match(script, /SCCACHE_MULTILEVEL_CHAIN: "disk"/u);
  assert.match(script, /SCCACHE_MAX_FRAME_LENGTH: SCCACHE_PROMOTION_MAX_FRAME_LENGTH/u);
  assert.match(script, /SCCACHE_PROMOTION_MAX_FRAME_LENGTH = "1073741824"/u);
  assert.match(script, /"--stop-server"/u);
  assert.match(script, /SCCACHE_DIR: promotionSccacheCacheDir\(\)/u);
  assert.match(script, /wikijump-promotion-sccache/u);
  assert.match(script, /multi_level/u);
  assert.match(script, /net\.connect\(SCCACHE_PROMOTION_SERVER_PORT, "127\.0\.0\.1"\)/u);
  assert.doesNotMatch(script, /net\.connect\(4226, "127\.0\.0\.1"\)/u);
});


test("artifact prepay uses the production Deepwell image build path", async () => {
  const script = await fs.readFile(path.join(repositoryRoot, "install/local/wikidot-verification/scripts/build-promotion-candidate-images.mjs"), "utf8");
  assert.match(script, /prepayDeepwellLeafArtifact/u);
  assert.match(script, /dockerBuildImage\(entry, sourceIdentity/u);
  assert.match(script, /prepay-deepwell-artifact/u);
})
