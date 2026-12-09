import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import test from "node:test";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (relative) => readFileSync(path.join(root, relative), "utf8");
const atLeast = (actual, minimum) => {
  const a = actual.split(".").map(Number);
  const b = minimum.split(".").map(Number);
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) {
    const delta = (a[i] ?? 0) - (b[i] ?? 0);
    if (delta !== 0) return delta > 0;
  }
  return true;
};
const lockedVersion = (lock, name) => {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = lock.match(new RegExp(`^${escaped}==([^\\s\\\\]+)`, "m"));
  assert.ok(match, `${name} is missing from its hash-locked requirements`);
  return match[1];
};

test("Python TLS bootstrap is hash-pinned and precedes all pip network installs", () => {
  const bootstrap = read("requirements-bootstrap.lock");
  const runtime = read("requirements.lock");
  const requirements = read("requirements.txt");
  const pypiRequirements = read("requirements-pypi.txt");
  const setup = read("scripts/setup-python-env.sh");

  assert.equal(lockedVersion(bootstrap, "pip"), "26.2.2");
  assert.equal(lockedVersion(bootstrap, "certifi"), "2026.10.19");
  assert.equal(lockedVersion(runtime, "certifi"), "2026.10.19");
  assert.match(requirements, /^certifi==2026\.10\.19$/m);
  assert.match(pypiRequirements, /^certifi==2026\.10\.19$/m);
  for (const name of ["pip", "certifi"]) {
    const section = bootstrap.split(/(?=^[A-Za-z0-9_.-]+==)/m).find((part) => part.startsWith(`${name}==`));
    assert.ok(section, `${name} lock entry is present`);
    assert.ok((section.match(/--hash=sha256:/g) ?? []).length >= 2, `${name} has distribution hashes`);
  }

  assert.match(setup, /uv >= 0\.13\.4 is required/u);
  assert.match(setup, /PYPI_INDEX_URL=https:\/\/pypi\.org\/simple\//u);
  const bootstrapInstall = setup.indexOf('"$UV_BIN" pip install');
  const applicationPipInstall = setup.indexOf('"$VENV/bin/python" -m pip install');
  const sourceFetch = setup.indexOf('git -C "$SOURCE_ROOT" fetch');
  assert.ok(bootstrapInstall >= 0, "uv installs the fixed trust bundle");
  assert.ok(applicationPipInstall > bootstrapInstall, "pip is invoked only after the bootstrap");
  assert.ok(sourceFetch > applicationPipInstall, "the pinned Git dependency is fetched after TLS bootstrap");
  const uvVersionGate = setup.indexOf("uv >= 0.13.4 is required; found");
  const venvCreation = setup.indexOf('python3 -m venv --clear "$VENV"');
  assert.ok(uvVersionGate >= 0 && venvCreation > uvVersionGate, "uv version is verified before any venv is created");
});

test("Rust TLS root bundles and verifiers are pinned to emSign-safe versions", () => {
  for (const relative of ["../../../deepwell/Cargo.lock", "../../../wws/Cargo.lock"]) {
    const lock = read(relative);
    const packages = lock.split(/^\[\[package\]\]$/m).slice(1).map((block) => {
      const name = block.match(/^name = "([^"]+)"$/m)?.[1];
      const version = block.match(/^version = "([^"]+)"$/m)?.[1];
      const deps = [...block.matchAll(/^ "([^"]+)",?$/gm)].map((match) => match[1]);
      return { name, version, deps };
    });
    for (const pkg of packages.filter((entry) => entry.name === "webpki-roots")) {
      assert.ok(atLeast(pkg.version, "1.0.10"), `${relative}: webpki-roots ${pkg.version} still contains the removed root`);
    }
    for (const pkg of packages.filter((entry) => entry.name === "webpki-root-certs")) {
      if (pkg.version.startsWith("0.")) {
        const shimTargets = pkg.deps
          .map((dep) => dep.match(/^webpki-root-certs (\d+\.\d+\.\d+)$/u)?.[1])
          .filter(Boolean);
        assert.ok(
          shimTargets.length > 0 && shimTargets.every((version) => atLeast(version, "1.0.10")),
          `${relative}: webpki-root-certs ${pkg.version} shim must use >= 1.0.10`,
        );
        continue;
      }
      assert.ok(atLeast(pkg.version, "1.0.10"), `${relative}: webpki-root-certs ${pkg.version} still contains the removed root`);
    }
    const verifiers = packages.filter((entry) => entry.name === "rustls-webpki");
    assert.ok(verifiers.length > 0, `${relative}: rustls-webpki is present`);
    for (const verifier of verifiers) {
      assert.ok(atLeast(verifier.version, "0.103.16"), `${relative}: rustls-webpki ${verifier.version} lacks the emSign intermediate rejection`);
    }
  }
});

test("all Deepwell and WWS image variants refresh OS roots before network use", () => {
  const dockerfiles = [
    "../../../install/local/deepwell/Dockerfile",
    "../../../install/local/wws/Dockerfile",
    "../../../install/dev/deepwell/Dockerfile",
    "../../../install/dev/wws/Dockerfile",
    "../../../install/prod/deepwell/Dockerfile",
    "../../../install/prod/wws/Dockerfile",
  ];
  const installRoot = "apt-get install -y --no-install-recommends ca-certificates";
  const networkCommands = ["cargo install", "cargo vendor", "cargo build", "rustup target add"];
  for (const relative of dockerfiles) {
    const source = read(relative);
    const froms = [...source.matchAll(/^FROM\s+(.+)$/gmu)];
    assert.ok(froms.length > 0, `${relative}: image stages are present`);
    const stages = froms.map((match, index) => {
      const endIndex = index + 1 < froms.length ? froms[index + 1].index : source.length;
      const tokens = match[1].trim().split(/\s+/u);
      return {
        base: tokens[0],
        name: tokens[1]?.toLowerCase() === "as" ? tokens[2] : null,
        body: source.slice(match.index, endIndex),
      };
    });
    const byName = new Map(stages.filter((stage) => stage.name).map((stage) => [stage.name.toLowerCase(), stage]));
    const buildArgs = new Map([...source.matchAll(/^ARG\s+([A-Z0-9_]+)=(\S+)$/gmu)].map((match) => [match[1], match[2]]));
    const resolveBase = (base) => {
      const variable = base.match(/^\$\{([A-Z0-9_]+)\}$/u);
      return variable ? buildArgs.get(variable[1]) ?? base : base;
    };
    const hardened = (stage, seen = new Set()) => {
      if (stage.body.includes(installRoot) && stage.body.includes("update-ca-certificates")) return true;
      if (seen.has(stage)) return false;
      seen.add(stage);
      const parent = byName.get(resolveBase(stage.base).toLowerCase());
      return parent ? hardened(parent, seen) : false;
    };
    for (const stage of stages) {
      const commands = stage.body.split("\n").filter((line) => !line.trimStart().startsWith("#")).join("\n");
      const networkUse = Math.min(
        ...networkCommands
          .map((command) => commands.indexOf(command))
          .filter((index) => index >= 0),
      );
      if (!Number.isFinite(networkUse)) continue;
      assert.ok(hardened(stage), `${relative}: stage ${stage.name ?? stage.base} inherits or installs refreshed roots`);
      if (commands.includes(installRoot)) {
        const caInstall = commands.indexOf(installRoot);
        const caRefresh = commands.indexOf("update-ca-certificates");
        assert.ok(caInstall < caRefresh, `${relative}: CA installation precedes activation`);
        assert.ok(caRefresh < networkUse, `${relative}: CA refresh precedes the first builder network use`);
      }
    }
    const runtime = stages.at(-1);
    assert.match(runtime.body, /apt-get install -y --no-install-recommends ca-certificates/u, `${relative}: final stage refreshes roots`);
    assert.match(runtime.body, /update-ca-certificates/u, `${relative}: final stage activates the updated roots`);
  }
});



test("Alpine-based infrastructure images refresh the OS CA bundle before use", () => {
  const dockerfiles = [
    "../../../install/prod/caddy/Dockerfile",
    "../../../install/local/caddy/Dockerfile",
    "../../../install/dev/caddy/Dockerfile",
    "../../../install/prod/framerail/Dockerfile",
    "../../../install/local/framerail/Dockerfile",
    "../../../install/dev/framerail/Dockerfile",
    "../../../install/local/postgres/Dockerfile",
    "../../../install/dev/postgres/Dockerfile",
    "../../../install/local/valkey/Dockerfile",
    "../../../install/dev/valkey/Dockerfile",
  ];
  for (const relative of dockerfiles) {
    const source = read(relative);
    assert.match(source, /apk add --no-cache --upgrade ca-certificates ca-certificates-bundle/u, `${relative}: refreshes the pinned base image CA bundle`);
  }
  for (const relative of ["../../../install/prod/caddy/Dockerfile", "../../../install/local/caddy/Dockerfile", "../../../install/dev/caddy/Dockerfile"]) {
    const source = read(relative);
    assert.equal((source.match(/apk add --no-cache --upgrade ca-certificates ca-certificates-bundle/g) ?? []).length, 2, `${relative}: refreshes roots in both the build and runtime stages`);
  }
});

test("Silo runtime copies the refreshed trust bundle into its package-manager-free image", () => {
  const source = read("../../../install/local/silo/Dockerfile");
  assert.match(source, /FROM debian:trixie-slim@sha256:[0-9a-f]{64} AS ca-bundle/u);
  assert.match(source, /apt-get install -y --no-install-recommends ca-certificates/u);
  assert.match(source, /update-ca-certificates/u);
  assert.match(source, /COPY --from=ca-bundle \/etc\/ssl\/certs\/ca-certificates\.crt \/etc\/ssl\/certs\/ca-certificates\.crt/u);
});
