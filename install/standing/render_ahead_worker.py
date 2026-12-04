#!/usr/bin/env python3
"""Keep certified render-ahead rows current for origin/develop.

The worker owns a detached source checkout under its state directory, builds
only the candidate Deepwell image when the renderer generator changes, and
repeatedly runs render_ahead.py. The campaign certificate written by that
command makes later runs delta-only; the first run after a renderer-generation
change remains a cold full render.
"""

from __future__ import annotations

import argparse
from datetime import UTC, datetime
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time


SCRIPT = Path(__file__).resolve()
STATE_SCHEMA = "wikijump.render_ahead_worker_state.v1"
FTML_PACKAGE = re.compile(
    r'\[\[package\]\]\nname = "(?P<name>ftml)"\nversion = "(?P<version>[^"]+)"\n'
    r'source = "[^"]+#(?P<revision>[0-9a-f]{40})"',
    re.MULTILINE,
)
RENDERER_EPOCH = re.compile(r"^pub const DEEPWELL_RENDERER_EPOCH: u32 = ([0-9]+);$", re.MULTILINE)
IMAGE_ID = re.compile(r"^sha256:[0-9a-f]{64}$")


def run(*args: str) -> str:
    result = subprocess.run(args, check=True, text=True, capture_output=True)
    return result.stdout


def default_state_dir() -> Path:
    state_home = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local" / "state"))
    return state_home / "wikijump" / "render-ahead-worker"


def git(repository: Path, *args: str) -> str:
    return run("git", "-C", str(repository), *args).strip()


def predicted_compiled_generator(source_root: Path) -> str:
    lock = (source_root / "deepwell" / "Cargo.lock").read_text(encoding="utf-8")
    package = FTML_PACKAGE.search(lock)
    generator_source = (source_root / "deepwell" / "src" / "services" / "render" / "generator.rs").read_text(
        encoding="utf-8"
    )
    epoch = RENDERER_EPOCH.search(generator_source)
    if package is None or epoch is None:
        raise RuntimeError("cannot predict the compiled renderer generator from the source checkout")
    return (
        f"{package.group('name')} v{package.group('version')}; "
        f"ftml-git/{package.group('revision')}; deepwell-render/v{epoch.group(1)}"
    )


def ensure_checkout(repository: Path, state_dir: Path) -> tuple[Path, str]:
    git(repository, "fetch", "origin", "develop")
    target = git(repository, "rev-parse", "origin/develop^{commit}")
    checkout = state_dir / "source"
    if not checkout.exists():
        state_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        git(repository, "worktree", "add", "--detach", str(checkout), target)
    else:
        dirty = git(checkout, "status", "--porcelain=v1", "--untracked-files=no")
        untracked = git(checkout, "ls-files", "--others", "--exclude-standard")
        if dirty or untracked:
            raise RuntimeError(f"worker source checkout is not clean: {checkout}")
        if git(checkout, "rev-parse", "HEAD^{commit}") != target:
            git(checkout, "checkout", "--detach", target)
    return checkout, target


def state_path(state_dir: Path) -> Path:
    return state_dir / "worker-state.json"


def load_state(state_dir: Path) -> dict:
    try:
        data = json.loads(state_path(state_dir).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {"schema": STATE_SCHEMA, "images": {}}
    if data.get("schema") != STATE_SCHEMA or not isinstance(data.get("images"), dict):
        return {"schema": STATE_SCHEMA, "images": {}}
    return data


def write_state(state_dir: Path, state: dict) -> None:
    state_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", dir=state_dir, prefix=".worker-state.", delete=False
    ) as output:
        json.dump(state, output, indent=2, sort_keys=True)
        output.write("\n")
        temporary = output.name
    os.chmod(temporary, 0o600)
    os.replace(temporary, state_path(state_dir))


def docker_image_present(image_id: str) -> bool:
    return subprocess.run(
        ["docker", "image", "inspect", image_id],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    ).returncode == 0


def build_deepwell_image(source_root: Path) -> str:
    build_script = (
        source_root
        / "install"
        / "local"
        / "wikidot-verification"
        / "scripts"
        / "build-promotion-candidate-images.mjs"
    )
    output = run(
        "node",
        str(build_script),
        "--source-root",
        str(source_root),
        "--prepay-deepwell-artifact",
    )
    result = json.loads(output.strip().splitlines()[-1])
    image_id = result.get("image_id")
    if not isinstance(image_id, str) or not IMAGE_ID.fullmatch(image_id):
        raise RuntimeError("candidate Deepwell build did not return one immutable image ID")
    return image_id


def image_for_generator(source_root: Path, source_commit: str, generator: str, state: dict) -> str:
    record = state["images"].get(generator)
    if isinstance(record, dict):
        image_id = record.get("image_id")
        if (
            record.get("source_commit") == source_commit
            and isinstance(image_id, str)
            and IMAGE_ID.fullmatch(image_id)
            and docker_image_present(image_id)
        ):
            return image_id
    image_id = build_deepwell_image(source_root)
    state["images"][generator] = {
        "image_id": image_id,
        "source_commit": source_commit,
        "built_at": datetime.now(UTC).isoformat(),
    }
    return image_id


def render_once(args: argparse.Namespace, state_dir: Path) -> dict:
    checkout, source_commit = ensure_checkout(args.repository, state_dir)
    generator = predicted_compiled_generator(checkout)
    state = load_state(state_dir)
    image_id = image_for_generator(checkout, source_commit, generator, state)
    write_state(state_dir, state)
    run_id = datetime.now(UTC).strftime("%Y%m%dT%H%M%S.%fZ")
    output_dir = state_dir / "runs" / run_id
    command = [
        sys.executable,
        str(checkout / "install" / "standing" / "render_ahead.py"),
        image_id,
        "--output-dir",
        str(output_dir),
        "--deepwell-container",
        args.deepwell_container,
        "--database-container",
        args.database_container,
        "--concurrency",
        str(args.concurrency),
    ]
    if args.freeze_writer_during_catch_up:
        command.append("--freeze-writer-during-catch-up")
    result = subprocess.run(command, text=True, capture_output=True, check=False)
    record = {
        "source_commit": source_commit,
        "compiled_generator": generator,
        "image_id": image_id,
        "output_dir": str(output_dir),
        "returncode": result.returncode,
    }
    if result.stdout.strip():
        record["stdout"] = result.stdout.strip()
    if result.stderr.strip():
        record["stderr_tail"] = result.stderr.strip().splitlines()[-20:]
    if result.returncode != 0:
        raise RuntimeError(f"render-ahead worker pass failed: {json.dumps(record, sort_keys=True)}")
    return record


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--repository",
        type=Path,
        default=SCRIPT.parents[2],
        help="repository used to fetch origin/develop and own the worker worktree",
    )
    parser.add_argument("--state-dir", type=Path, default=default_state_dir())
    parser.add_argument("--deepwell-container", default="wikijump-standing-deepwell-1")
    parser.add_argument("--database-container", default="wikijump-standing-database-1")
    parser.add_argument("--concurrency", type=int, default=16)
    parser.add_argument(
        "--freeze-writer-during-catch-up",
        action="store_true",
        help="pass the writer-freeze catch-up mode through to render_ahead.py",
    )
    parser.add_argument("--interval-seconds", type=float, default=900.0)
    parser.add_argument("--once", action="store_true")
    args = parser.parse_args()
    if args.concurrency < 1 or args.interval_seconds < 1:
        raise ValueError("concurrency and interval must be positive")
    return args


def main() -> int:
    args = parse_args()
    args.state_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    while True:
        try:
            record = render_once(args, args.state_dir)
        except Exception as error:
            print(json.dumps({"status": "fail", "error": str(error)}, sort_keys=True), flush=True)
            if args.once:
                return 1
        else:
            print(json.dumps({"status": "pass", **record}, sort_keys=True), flush=True)
            if args.once:
                return 0
        time.sleep(args.interval_seconds)


if __name__ == "__main__":
    raise SystemExit(main())
