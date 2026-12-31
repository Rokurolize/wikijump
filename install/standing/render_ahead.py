#!/usr/bin/env python3
"""Render saved pages ahead of a Deepwell renderer-generation switch.

A renderer epoch or FTML bump makes every saved page stale, and Deepwell
refuses stale output. Rerendering only after activation therefore holds the
site in maintenance for the whole rerender. This command runs the `render-ahead`
action of the image that is about to be activated against the live database
while the current Deepwell keeps serving. The new Deepwell promotes the rows
when it starts, so activation costs a container restart.

The one-off container copies the environment and configuration mount of the
running Deepwell container and joins its network namespace, so it reaches the
same database, cache, and object store. Its entrypoint is the Deepwell binary,
not the image start script, so no migration is recorded: the command only runs
the image's idempotent render-ahead table migration, which keeps the serving
build's own migration check (and a rollback to it) working.

Rendering also refreshes link rows. Backlinks, OrphanedPages, WantedPages,
and page queries using ListPages/CountPages link_to= read those rows. Deepwell
reports every page whose render read the link graph. A link reader rendered
early in that pass may have read links that later renders changed, so the
readers are rendered again, alone, until a round leaves every link unchanged.
If links continue to change after the bounded rounds, the run fails closed:
even a nondeterministic reader can leave another reader with stale output.
Pages that miss the serving render deadline under concurrent load are retried
alone and then once with a longer one-shot deadline
(docs/agents/compatibility/execution.md). A text-block store request that
crosses the bucket's per-request timeout under the same load is retried the
same way: alone, the write pressure that starved it is gone. Two failure
classes are reported but do not stop the run: a render discarded because a
newer revision superseded it mid-render (the newer revision renders on
demand, like any page edited after a promotion), a render blocked past its
database lock timeout (retried after the catch-up freeze lifts), and a page
that still misses the deadline after the extended-deadline retry (a property
of that page's parse cost, tracked separately from the promotion). Any other
failure stops the run. A final dry run checks the whole site.

Each run renders every stale page itself: rows left by an earlier run are not
reused, because only this run's own passes know which pages read links.

`--freeze-writer-during-catch-up` stops the race with live writes for the final
convergence segment only. When the first whole-site verify still finds stale
pages, the serving Deepwell is paused after proving it has gone quiet, every
catch-up round and the link-reader settle that follows run while it is frozen,
and it is resumed and checked before this command returns on every exit path.
Pages whose frozen renders failed only because they were blocked on database
locks are rendered again after that verified resume, with a finite per-page
attempt budget and counts in the summary. The pause is bounded and fails
closed if quiescence cannot be proven, if the resume check fails, or if the
bound is exceeded. Without the flag, standalone runs keep the historical
always-live behavior.

The full pass dominates render-ahead wall-clock (about 97% on recent
generation changes: every stale page must render exactly once, so the pass is
pure throughput). Two controller-side levers keep that throughput visible and
scalable without touching the renderer's selection, validity, or convergence
rules:

* Per-pass overhead accounting: each pass entry records `overhead_seconds`
  (controller wall-clock minus the image's own render time, i.e. container
  startup and log handling), and every link-digest snapshot is timed into
  the summary's `link_digest_timings`.
* Sharded full pass (`--shards`, default 1): the full pass renders disjoint
  chunks of the live page-ID space in concurrent containers through the same
  `render_pass` primitive and merges their summaries. Shard 1 is the exact
  historical behavior. Only the full pass shards: reader rounds, deadline
  tail retries, and the dry-run verify stay single invocations.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
from datetime import UTC, datetime
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import time
from urllib.parse import parse_qsl, urlsplit, urlunsplit


MIGRATION_PATH = "/opt/deepwell/migrations/20261014120000_page_revision_render_ahead.sql"
DEEPWELL_BINARY = "/usr/local/bin/deepwell"
CONFIG_PATH = "/etc/deepwell.toml"
# Only live pages with a current revision are eligible for render-ahead.
# Historical connections on deleted pages are still retained in the database,
# but they cannot be re-rendered. Excluding them here keeps the link probe's
# candidate set aligned with the renderer's active-page selection.
# Per-page link content: endpoints, type and count, not row timestamps, which
# rendering rewrites even when the links are unchanged.
LINK_DIGEST_QUERY = """
SELECT links.page_id, encode(sha256(convert_to(string_agg(row, ',' ORDER BY row), 'UTF8')), 'hex') FROM (
  SELECT from_page_id AS page_id, 'c' || ROW(to_page_id, connection_type, count)::text AS row
  FROM page_connection
  UNION ALL
  SELECT from_page_id, 'm' || ROW(to_site_id, to_page_slug, connection_type, count)::text
  FROM page_connection_missing
  UNION ALL
  SELECT page_id, 'l' || ROW(url, count)::text FROM page_link
) AS links
JOIN page AS source_page ON source_page.page_id = links.page_id
WHERE source_page.deleted_at IS NULL
  AND source_page.latest_revision_id IS NOT NULL
GROUP BY links.page_id;
"""
# Every live page ID, for sharding the full pass. This is deliberately a
# superset of the stale set, not a copy of the renderer's staleness
# predicate: the image still applies its own selection (including the
# ahead-row validity rule) inside each chunk, so a controller/image skew can
# only leave pages stale, which the final verify fails closed on. Chunking
# the whole live space (rather than a predicted-stale subset) guarantees
# every live page belongs to exactly one shard, so sharding cannot miss one.
LIVE_PAGE_IDS_QUERY = """
SELECT page.page_id FROM page
WHERE page.deleted_at IS NULL
  AND page.latest_revision_id IS NOT NULL
ORDER BY page.page_id;
"""
# Mirrors the image's per-pass failure report cap: merged shard summaries
# keep every failed page ID (the tail-retry path needs the complete list)
# but truncate the verbose per-failure details the same way.
MAX_REPORTED_FAILURES = 50
IMAGE_ID = re.compile(r"sha256:[0-9a-f]{64}")
IDEMPOTENT_STATEMENT = re.compile(
    r"^(CREATE TABLE IF NOT EXISTS|CREATE INDEX IF NOT EXISTS)\s", re.IGNORECASE
)
SUMMARY_SCHEMA = "wikijump.render_ahead_summary.v1"
CAMPAIGN_SCHEMA = "wikijump.render_ahead_campaign.v1"
RENDER_TIMEOUT = re.compile(r"^render-timeout-ms\s*=\s*[0-9]+\s*$", re.MULTILINE)
DEFAULT_PAGE_CONCURRENCY = 24
DEFAULT_RENDER_CONCURRENCY = 16
RENDER_CONCURRENCY = re.compile(r"^render-concurrency\s*=\s*[0-9]+\s*$", re.MULTILINE)
DEADLINE_MARKERS = ("deadline has elapsed", "due to timeout")
# The bucket request timeout (deepwell's BUCKET_REQUEST_TIMEOUT) surfaces as
# a reqwest "operation timed out" on the text-block PUT. It is a load
# latency tail, not a property of the page: the same page renders once the
# concurrent write pressure is gone, so it belongs to the tail-retry class.
STORAGE_TIMEOUT_MARKERS = ("operation timed out",)
POSTGRES_SHARED_MEMORY_MARKERS = ("could not resize shared memory segment",)
TAIL_RETRY_MARKERS = DEADLINE_MARKERS + STORAGE_TIMEOUT_MARKERS + POSTGRES_SHARED_MEMORY_MARKERS
# A render that a newer revision superseded mid-render is discarded by
# deepwell (page_revision/service.rs). The discard is the correct outcome,
# not a failure of the page: the newer revision is the one that must
# render, and it does so on demand. These failures are reported but never
# retried and never stop the run.
SUPERSEDED_MARKERS = ("was superseded by revision", "discarding the stale render")
# A link reader's own links can be read by another reader, so each level of
# that chain needs one more round of reader renders. The bound was 4 until
# promotion run 20261201c: the grown import corpus left two deterministic
# pages still settling after 4 rounds (their link rows move only because
# the graph around them is still settling), so the bound is 8. A chain
# deeper than the bound still fails closed.
MAX_READER_ROUNDS = 8
MOP_UP_ATTEMPTS_PER_PAGE = 2


def run(*args: str, input_text: str | None = None) -> str:
    result = subprocess.run(
        args, check=True, text=True, capture_output=True, input=input_text
    )
    return result.stdout


def read_priority(state_dir: Path) -> list[int]:
    try:
        values = json.loads((state_dir / "slow-pages").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []
    if not isinstance(values, list):
        return []
    return [v for v in values[:MAX_REPORTED_FAILURES] if type(v) is int and 0 < v < 2**63]


def save_priority(state_dir: Path, passes: list[dict[str, object]]) -> None:
    costs: dict[int, int] = {}
    for entry in passes:
        for timing in entry["summary"].get("slowest_renders", []):
            page = timing["page_id"]
            costs[page] = max(costs.get(page, 0), timing["elapsed_ms"])
    if costs:
        ranked = sorted(costs, key=lambda page: (-costs[page], page))
        with tempfile.NamedTemporaryFile("w", dir=state_dir, delete=False) as output:
            json.dump(ranked[:MAX_REPORTED_FAILURES], output)
        os.replace(output.name, state_dir / "slow-pages")


def default_campaign_state_dir() -> Path:
    state_home = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local" / "state"))
    return state_home / "wikijump" / "render-ahead-campaigns"


def campaign_certificate_path(state_dir: Path, compiled_generator: str) -> Path:
    digest = hashlib.sha256(compiled_generator.encode("utf-8")).hexdigest()
    return state_dir / f"{digest}.json"


def read_campaign_certificate(
    state_dir: Path, compiled_generator: str
) -> dict[str, object] | None:
    path = campaign_certificate_path(state_dir, compiled_generator)
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    readers = data.get("link_reader_page_ids")
    if (
        data.get("schema") != CAMPAIGN_SCHEMA
        or data.get("status") != "pass"
        or data.get("compiled_generator") != compiled_generator
        or data.get("stale_without_valid_ahead") != 0
        or not isinstance(readers, list)
        or not all(isinstance(page_id, int) for page_id in readers)
    ):
        return None
    return data


def write_campaign_certificate(
    state_dir: Path, certificate: dict[str, object]
) -> Path:
    state_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    path = campaign_certificate_path(state_dir, str(certificate["compiled_generator"]))
    with tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", dir=state_dir, prefix=f".{path.name}.", delete=False
    ) as output:
        json.dump(certificate, output, indent=2, sort_keys=True)
        output.write("\n")
        temporary = output.name
    os.chmod(temporary, 0o600)
    os.replace(temporary, path)
    return path


def invalidate_campaign_certificate(state_dir: Path, compiled_generator: str) -> None:
    try:
        campaign_certificate_path(state_dir, compiled_generator).unlink()
    except FileNotFoundError:
        pass


def invalidate_campaign_certificates(state_dir: Path) -> int:
    """Invalidate every converged-campaign certificate before unaccounted renders.

    Page-limited promotion catch-up renders use the image directly rather than
    this module's whole-campaign conclusion. Dropping the certificates is the
    conservative fence: a later campaign falls back to a cold full render
    instead of mistaking those rows for link-settled output.
    """
    removed = 0
    try:
        paths = list(state_dir.glob("*.json"))
    except OSError:
        return 0
    for path in paths:
        try:
            path.unlink()
        except FileNotFoundError:
            pass
        else:
            removed += 1
    return removed


@contextlib.contextmanager
def campaign_lock(state_dir: Path):
    state_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (state_dir / "campaign.lock").open("a", encoding="utf-8") as lock_file:
        fcntl.flock(lock_file.fileno(), fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(lock_file.fileno(), fcntl.LOCK_UN)


def sql_statements(sql: str) -> list[str]:
    """Split a migration into statements, dropping comments and blank lines."""
    lines = [
        line for line in sql.splitlines() if line.strip() and not line.lstrip().startswith("--")
    ]
    return [statement.strip() for statement in "\n".join(lines).split(";") if statement.strip()]


def require_idempotent_migration(sql: str) -> None:
    statements = sql_statements(sql)
    if not statements:
        raise ValueError("render-ahead migration is empty")
    for statement in statements:
        if IDEMPOTENT_STATEMENT.match(statement) is None:
            raise ValueError(
                "render-ahead migration must only create tables or indexes IF NOT EXISTS: "
                + statement.splitlines()[0]
            )


def container_inspect(container: str) -> dict[str, object]:
    [inspected] = json.loads(run("docker", "inspect", container))
    state = inspected.get("State") or {}
    if not state.get("Running"):
        raise RuntimeError(f"{container} is not running")
    return inspected


def config_mount(inspected: dict[str, object]) -> str:
    for mount in inspected.get("Mounts") or []:
        if mount.get("Destination") == CONFIG_PATH:
            return str(mount["Source"])
    raise RuntimeError(f"Deepwell container has no {CONFIG_PATH} mount")


SERVING_ONLY_ENV_KEYS = frozenset(
    {
        "DEEPWELL_RUNTIME_ACTION",
        "TOKIO_WORKER_THREADS",
        "MALLOC_ARENA_MAX",
        "_RJEM_MALLOC_CONF",
    }
)


def runtime_environment(inspected: dict[str, object]) -> dict[str, str]:
    environment = {}
    for entry in (inspected.get("Config") or {}).get("Env") or []:
        key, _, value = entry.partition("=")
        if key.startswith("DEEPWELL_RENDER") or key in SERVING_ONLY_ENV_KEYS:
            continue
        environment[key] = value
    for required in ("DATABASE_URL", "REDIS_URL", "DEEPWELL_RPC_TOKEN"):
        if required not in environment:
            raise RuntimeError(f"Deepwell container environment lacks {required}")
    return environment


def database_url_without_parallel_workers(database_url: str) -> str:
    parts = urlsplit(database_url)
    option = "options[max_parallel_workers_per_gather]"
    settings = [
        value
        for key, value in parse_qsl(parts.query, keep_blank_values=True)
        if key == option
    ]
    if settings and settings[-1] == "0":
        return database_url
    parameter = "options%5Bmax_parallel_workers_per_gather%5D=0"
    query = f"{parts.query}&{parameter}" if parts.query else parameter
    return urlunsplit((parts.scheme, parts.netloc, parts.path, query, parts.fragment))


def render_ahead_settings(
    concurrency: int,
    batch_size: int,
    not_before: str | None,
    page_ids: list[int] | None = None,
    dry_run: bool = False,
) -> dict[str, str]:
    settings = {
        "DEEPWELL_RUNTIME_ACTION": "render-ahead",
        "DEEPWELL_RENDER_AHEAD_DRY_RUN": "true" if dry_run else "false",
        "DEEPWELL_RENDER_AHEAD_CONCURRENCY": str(concurrency),
        "DEEPWELL_RENDER_AHEAD_BATCH_SIZE": str(batch_size),
    }
    if not_before is not None:
        settings["DEEPWELL_RENDER_AHEAD_NOT_BEFORE"] = not_before
    if page_ids is not None:
        if not page_ids:
            raise ValueError("a page-limited render-ahead run needs page IDs")
        settings["DEEPWELL_RENDER_AHEAD_PAGE_IDS"] = ",".join(map(str, page_ids))
    return settings


def failures_only(summary: dict[str, object], markers: tuple[str, ...]) -> bool:
    failures = summary["failures"]
    return len(failures) == summary["failed"] and all(
        any(marker in failure["error"] for marker in markers)
        for failure in failures
    )


def deadline_only(summary: dict[str, object]) -> bool:
    """Whether every failure of a pass is the renderer deadline."""
    return failures_only(summary, DEADLINE_MARKERS)


def tail_retryable_only(summary: dict[str, object]) -> bool:
    """Whether every failure of a pass is the renderer deadline or a
    transient storage timeout: the two classes the tail retries exist for."""
    return failures_only(summary, TAIL_RETRY_MARKERS)


def is_superseded(failure: dict[str, object]) -> bool:
    """Whether a failure is a render discarded because a newer revision
    superseded it mid-render."""
    return any(marker in failure["error"] for marker in SUPERSEDED_MARKERS)


def lock_blocked_pages(summary: dict[str, object]) -> set[int]:
    page_ids = summary.get("lock_blocked_page_ids")
    if isinstance(page_ids, list):
        return {int(page_id) for page_id in page_ids}
    failures = summary.get("failures")
    if not isinstance(failures, list):
        return set()
    return {
        int(failure["page_id"])
        for failure in failures
        if isinstance(failure, dict)
        and failure.get("lock_blocked") is True
        and "page_id" in failure
    }


def split_lock_blocked(summary: dict[str, object]):
    blocked = lock_blocked_pages(summary)
    if not blocked:
        return summary, []
    page_ids = summary["failed_page_ids"]
    kept_page_ids = [page_id for page_id in page_ids if page_id not in blocked]
    indexed_failures = list(zip(page_ids, summary.get("failures") or []))
    filtered = dict(summary)
    filtered["failed"] = len(kept_page_ids)
    filtered["failed_page_ids"] = kept_page_ids
    filtered["failures"] = [
        failure for page_id, failure in indexed_failures if page_id not in blocked
    ]
    return filtered, sorted(blocked)


def absorb_lock_blocked(summary: dict[str, object], name: str) -> dict[str, object]:
    summary, blocked = split_lock_blocked(summary)
    if blocked:
        print(
            f"render-ahead {name}: {len(blocked)} render(s) blocked by database locks "
            f"(deferred): {blocked[:20]}"
        )
    return summary


def split_superseded(summary: dict[str, object]):
    """Split a pass summary into (the summary without its superseded
    failures, the superseded page IDs). When the failure details are
    truncated the summary is returned unchanged: an unreported failure
    cannot be classified, so nothing is set aside."""
    page_ids = summary["failed_page_ids"]
    if not page_ids:
        return summary, []
    failures = summary.get("failures")
    if (
        failures is None
        or len(failures) != summary["failed"]
        or len(page_ids) != len(failures)
    ):
        return summary, []
    kept = [
        (page_id, failure)
        for page_id, failure in zip(page_ids, failures)
        if not is_superseded(failure)
    ]
    dropped = [
        page_id
        for page_id, failure in zip(page_ids, failures)
        if is_superseded(failure)
    ]
    if not dropped:
        return summary, []
    filtered = dict(summary)
    filtered["failed"] = len(kept)
    filtered["failed_page_ids"] = [page_id for page_id, _ in kept]
    filtered["failures"] = [failure for _, failure in kept]
    return filtered, dropped


def config_with_render_timeout(config: str, timeout_ms: int) -> str:
    matches = RENDER_TIMEOUT.findall(config)
    if len(matches) != 1:
        raise ValueError("Deepwell config must set render-timeout-ms exactly once")
    return RENDER_TIMEOUT.sub(f"render-timeout-ms = {timeout_ms}", config)


def config_for_render_ahead(
    config: str,
    *,
    timeout_ms: int | None = None,
    render_concurrency: int | None = None,
) -> str:
    updated = config
    if timeout_ms is not None:
        updated = config_with_render_timeout(updated, timeout_ms)
    if render_concurrency is not None:
        matches = RENDER_CONCURRENCY.findall(updated)
        if len(matches) != 1:
            raise ValueError("Deepwell config must set render-concurrency exactly once")
        updated = RENDER_CONCURRENCY.sub(f"render-concurrency = {render_concurrency}", updated)
    return updated


def parse_summary(output: str, dry_run: bool = False) -> dict[str, object]:
    summaries = []
    for line in output.splitlines():
        if not line.startswith("{"):
            continue
        value = json.loads(line)
        if value.get("action") == "render-ahead":
            summaries.append(value)
    if len(summaries) != 1:
        raise RuntimeError("render-ahead did not print exactly one summary")
    summary = summaries[0]
    if summary.get("dry_run") is not dry_run:
        raise RuntimeError("render-ahead summary does not match the requested mode")
    return summary


def psql(database_container: str, sql: str) -> str:
    return run(
        "docker",
        "exec",
        "-i",
        database_container,
        "sh",
        "-c",
        'PGPASSWORD="$POSTGRES_PASSWORD" exec psql -h 127.0.0.1 -U "$POSTGRES_USER" '
        '-d "$POSTGRES_DB" -At -v ON_ERROR_STOP=1 --single-transaction',
        input_text=sql,
    ).strip()


def link_digests(database_container: str) -> dict[str, str]:
    rows = psql(database_container, LINK_DIGEST_QUERY).splitlines()
    return dict(row.split("|", 1) for row in rows)


def changed_pages(before: dict[str, str], after: dict[str, str]) -> list[int]:
    return sorted(int(page) for page in before.keys() | after.keys() if before.get(page) != after.get(page))


def live_page_ids(database_container: str) -> list[int]:
    """Every live page ID, ascending. The sharding superset: see LIVE_PAGE_IDS_QUERY."""
    return [int(line) for line in psql(database_container, LIVE_PAGE_IDS_QUERY).splitlines()]


def split_shards(page_ids: list[int], shards: int) -> list[list[int]]:
    """Split page IDs into contiguous non-empty chunks for concurrent shards.

    Chunks are disjoint, preserve ascending order, and cover every input ID,
    so each live page renders in exactly one shard. Never emits an empty
    chunk: the image rejects an empty page-ID list.
    """
    if shards < 1:
        raise ValueError("shards must be positive")
    if shards == 1:
        return [list(page_ids)]
    width, remainder = divmod(len(page_ids), shards)
    chunks = []
    start = 0
    for index in range(shards):
        stop = start + width + (1 if index < remainder else 0)
        if stop > start:
            chunks.append(page_ids[start:stop])
        start = stop
    return chunks


def merge_summaries(summaries: list[dict[str, object]]) -> dict[str, object]:
    """Merge concurrent shard summaries into one pass-shaped summary.

    Counts add up; page-ID sets union; verbose failure details truncate the
    way the image truncates them, while `failed_page_ids` stays complete for
    the tail-retry path. Shards must agree on generator, action mode, and
    settings: a skew means the shards did not render the same thing, so the
    run must stop rather than merge.
    """
    if not summaries:
        raise ValueError("merging needs at least one shard summary")
    first = summaries[0]
    for key in ("compiled_generator", "action", "dry_run", "batch_size", "concurrency"):
        values = {summary[key] for summary in summaries}
        if len(values) != 1:
            raise RuntimeError(f"shard summaries disagree on {key}: {sorted(map(str, values))}")
    elapsed = [summary["elapsed_ms"] for summary in summaries]
    if not all(isinstance(value, int) for value in elapsed):
        raise RuntimeError("shard summaries must report integer elapsed_ms")
    failures: list[object] = []
    for summary in summaries:
        details = summary["failures"]
        if not isinstance(details, list):
            raise RuntimeError("shard summaries must report a failures list")
        failures.extend(details)
    slowest: list[dict[str, object]] = []
    for summary in summaries:
        entries = summary["slowest_renders"]
        if not isinstance(entries, list):
            raise RuntimeError("shard summaries must report a slowest_renders list")
        slowest.extend(entries)
    slowest.sort(key=lambda entry: (-entry["elapsed_ms"], entry["page_id"]))
    rendered = sum(summary["rendered"] for summary in summaries)
    wall_ms = max(elapsed)
    return {
        **first,
        "candidates": sum(summary["candidates"] for summary in summaries),
        "rendered": rendered,
        "failed": sum(summary["failed"] for summary in summaries),
        "failed_page_ids": sorted(
            {page for summary in summaries for page in summary["failed_page_ids"]}
        ),
        "lock_blocked_page_ids": sorted(
            {page for summary in summaries for page in summary.get("lock_blocked_page_ids") or []}
        ),
        "link_reader_page_ids": sorted(
            {page for summary in summaries for page in summary["link_reader_page_ids"]}
        ),
        "stale_without_valid_ahead": sum(
            summary["stale_without_valid_ahead"] for summary in summaries
        ),
        "elapsed_ms": wall_ms,
        "rows_per_sec": rendered / (wall_ms / 1000) if wall_ms > 0 else 0.0,
        "failures": failures[:MAX_REPORTED_FAILURES],
        "slow_renders": sum(summary["slow_renders"] for summary in summaries),
        "slowest_renders": slowest[:MAX_REPORTED_FAILURES],
    }


def record_pass(
    passes: list[dict[str, object]],
    name: str,
    settings: dict[str, str],
    extended: bool,
    duration_seconds: float,
    summary: dict[str, object],
) -> None:
    """Append one pass entry, splitting controller overhead out of the total.

    `overhead_seconds` is the wall-clock the image did not spend rendering:
    container startup, environment handling, and log capture. It is the only
    part of a pass the controller can shrink without touching the renderer.
    """
    elapsed_ms = summary["elapsed_ms"]
    if not isinstance(elapsed_ms, int):
        raise RuntimeError("pass summary must report integer elapsed_ms")
    passes.append(
        {
            "pass": name,
            "settings": {
                key: value for key, value in settings.items() if key != "DEEPWELL_RUNTIME_ACTION"
            },
            "config": "extended-deadline" if extended else "serving",
            "duration_seconds": duration_seconds,
            "overhead_seconds": duration_seconds - elapsed_ms / 1000,
            "summary": summary,
        }
    )


def utc_now() -> str:
    return datetime.now(UTC).isoformat().replace("+00:00", "Z")


def render_pass(
    image: str,
    deepwell_container: str,
    config_source: str,
    environment: dict[str, str],
    settings: dict[str, str],
    log_path: Path,
) -> dict[str, object]:
    environment = {
        **environment,
        "DATABASE_URL": database_url_without_parallel_workers(environment["DATABASE_URL"]),
    }
    with tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", prefix="render-ahead-env.", delete=False
    ) as env_file:
        os.chmod(env_file.name, 0o600)
        for key, value in {**environment, **settings}.items():
            if "\n" in value:
                raise ValueError(f"{key} is not a single-line environment value")
            env_file.write(f"{key}={value}\n")
    try:
        result = subprocess.run(
            (
                "docker",
                "run",
                "--rm",
                "--network",
                f"container:{deepwell_container}",
                "--env-file",
                env_file.name,
                "--volume",
                f"{config_source}:{CONFIG_PATH}:ro",
                "--entrypoint",
                DEEPWELL_BINARY,
                image,
                CONFIG_PATH,
            ),
            check=False,
            text=True,
            capture_output=True,
        )
    finally:
        os.unlink(env_file.name)
    log_path.write_text(result.stdout + result.stderr, encoding="utf-8")
    if result.returncode != 0:
        raise RuntimeError(f"render-ahead exited {result.returncode}; see {log_path}")
    return parse_summary(
        result.stdout, settings["DEEPWELL_RENDER_AHEAD_DRY_RUN"] == "true"
    )


def link_readers(summary: dict[str, object]) -> set[int]:
    """Pages of one pass whose render read the link graph."""
    readers = summary.get("link_reader_page_ids")
    if not isinstance(readers, list):
        raise RuntimeError(
            "the render image does not report link readers; it predates this tool"
        )
    return set(readers)


def absorb_superseded(summary: dict[str, object], name: str) -> dict[str, object]:
    """Set a pass's superseded renders aside, reporting their page IDs.
    Returns the summary without them."""
    summary, superseded = split_superseded(summary)
    if superseded:
        print(
            f"render-ahead {name}: {len(superseded)} render(s) discarded "
            "because a newer revision superseded them (non-fatal): "
            f"{superseded[:20]}"
        )
    return summary


def render_with_deadline_tail(render, name, cutoff, pages=None):
    """Render, then retry pages that only missed the serving deadline or hit
    a transient storage timeout: alone, then once with the extended deadline.
    Returns how many pages the first pass selected and every pass's link
    readers. Superseded renders, and pages that still miss the deadline
    after the extended-deadline retry, are reported and set aside rather
    than stopping the run; any other failure stops it."""
    summary = render(name, cutoff, pages)
    selected = summary["candidates"]
    readers = link_readers(summary)
    summary = absorb_superseded(summary, name)
    summary = absorb_lock_blocked(summary, name)
    for tail, extended in (("tail-serial", False), ("tail-extended-deadline", True)):
        failed = summary["failed_page_ids"]
        if not failed:
            break
        if not tail_retryable_only(summary):
            raise RuntimeError(
                f"{name} has failures other than the render deadline "
                "or a transient storage timeout"
            )
        # Alone, a page must meet the serving deadline; with the extended
        # deadline nothing is racing it, so those renders run side by side.
        summary = render(f"{name}-{tail}", cutoff, failed, serial=not extended, extended=extended)
        readers |= link_readers(summary)
        summary = absorb_superseded(summary, f"{name}-{tail}")
        summary = absorb_lock_blocked(summary, f"{name}-{tail}")
    if summary["failed_page_ids"]:
        if deadline_only(summary):
            print(
                f"render-ahead {name}: {len(summary['failed_page_ids'])} page(s) "
                "still miss the deadline after the extended-deadline retry "
                f"(non-fatal): {summary['failed_page_ids'][:20]}"
            )
        else:
            raise RuntimeError(
                f"{name} could not render pages even with the extended deadline: "
                f"{summary['failed_page_ids'][:20]}"
            )
    return selected, readers


def render_full_sharded(render, name, cutoff, chunks, *, serial=False, extended=False):
    """Render one logical pass as concurrent disjoint page-ID shards.

    Each chunk runs through the same `render` callable as the serial path, so
    settings, log files, and summary shapes keep their meaning; chunks are
    recorded as `<name>-shard-<index>` in index order for a deterministic
    summary. Returns the merged summary, shaped like one pass summary for
    the settle loop and the tail-retry path. A shard failure stops the run:
    still-queued shards are cancelled and the first error propagates, so a
    partial shard can never be mistaken for a complete pass.
    """
    if not chunks:
        raise ValueError("sharding needs at least one chunk")
    if any(not chunk for chunk in chunks):
        raise ValueError("shard chunks must be non-empty")
    results: dict[int, dict[str, object]] = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=len(chunks)) as pool:
        pending = {
            pool.submit(
                render, f"{name}-shard-{index}", cutoff, chunk,
                serial=serial, extended=extended,
            ): index
            for index, chunk in enumerate(chunks)
        }
        try:
            for future in concurrent.futures.as_completed(pending):
                results[pending[future]] = future.result()
        except BaseException:
            pool.shutdown(cancel_futures=True)
            raise
    return merge_summaries([results[index] for index in sorted(results)])


def _digest_snapshot(digests, timings=None):
    """A link-digest snapshot function that times itself into `timings`.

    The snapshots scan the whole link graph, so their cost is the
    controller-side counterpart to the render passes.
    """
    def snapshot(stage):
        started = time.monotonic()
        try:
            return digests()
        finally:
            if timings is not None:
                timings.append({"stage": stage, "digest_seconds": time.monotonic() - started})

    return snapshot


def _settle_link_readers(render, snapshot, readers, changed, *, pass_prefix, stage_prefix):
    """Render the link readers until a round leaves every link unchanged.

    A reader may have observed links before another render rewrote them, so
    the readers render again, alone, while digests keep moving. Fails closed
    when the graph never settles: a continually moving reader cannot be
    declared safe without dependency provenance proving that its output is
    independent of those changes. Returns the accumulated reader set and the
    pages whose links changed in every round.
    """
    readers = set(readers)
    changed = set(changed)
    moving: set[int] | None = None
    for number in range(1, MAX_READER_ROUNDS + 1):
        if not changed or not readers:
            return sorted(readers), sorted(moving or ())
        links_before = snapshot(f"links-before-{stage_prefix}readers-{number}")
        requested = sorted(readers)
        selected, round_readers = render_with_deadline_tail(
            render, f"{pass_prefix}link-readers-{number}", utc_now(), requested
        )
        if selected != len(requested):
            raise RuntimeError(
                f"link-reader round {number} selected {selected} of "
                f"{len(requested)} reader pages: {requested[:20]}"
            )
        readers |= round_readers
        changed = set(changed_pages(links_before, snapshot(f"links-after-{stage_prefix}readers-{number}")))
        moving = changed if moving is None else moving & changed
    if changed:
        suspected_stochastic = changed & (moving or set())
        raise RuntimeError(
            f"links of {len(changed)} pages did not settle after "
            f"{MAX_READER_ROUNDS} link-reader rounds: {sorted(changed)[:20]}; "
            f"{len(suspected_stochastic)} changed in every round. "
            "A subsequent reader may have observed an earlier link snapshot"
        )
    return sorted(readers), []


def render_until_links_settle(render, digests, cutoff, timings=None, known_readers=()):
    """Render every stale page once, then the link readers until their links
    settle. Every successful run ends with an unchanged graph: a reader may
    have observed links before another concurrent reader rewrote them. A
    continually moving reader cannot be declared safe without dependency
    provenance proving that its output is independent of those changes.

    `known_readers` carries forward the readers of a certified earlier
    campaign. When this run renders only the rows invalidated since that
    campaign, those readers still have to participate in any settle round:
    the delta can move the same graph their saved output read.

    When `timings` is a list, each link-digest snapshot appends its stage
    and wall-clock there.
    """
    snapshot = _digest_snapshot(digests, timings)

    links_before = snapshot("links-before-full")
    _, readers = render_with_deadline_tail(render, "full", cutoff)
    readers = set(known_readers) | readers
    changed = set(changed_pages(links_before, snapshot("links-after-full")))
    return _settle_link_readers(
        render, snapshot, readers, changed, pass_prefix="", stage_prefix=""
    )


def image_identity(image: str) -> str:
    image_id = run("docker", "image", "inspect", "--format", "{{.Id}}", image).strip()
    if IMAGE_ID.fullmatch(image_id) is None:
        raise RuntimeError(f"{image} has no immutable image ID")
    return image_id



def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--image", required=True, help="Deepwell image ID to render with")
    parser.add_argument("--deepwell-container", default="wikijump-standing-deepwell-1")
    parser.add_argument("--database-container", default="wikijump-standing-database-1")
    parser.add_argument(
        "--concurrency",
        type=int,
        default=int(os.environ.get("DEEPWELL_RENDER_AHEAD_CONCURRENCY", DEFAULT_PAGE_CONCURRENCY)),
    )
    parser.add_argument(
        "--render-concurrency",
        type=int,
        default=int(os.environ.get("DEEPWELL_RENDER_AHEAD_CPU_CONCURRENCY", DEFAULT_RENDER_CONCURRENCY)),
        help="CPU render slots independent of concurrent page transactions",
    )
    parser.add_argument("--batch-size", type=int, default=200)
    parser.add_argument(
        "--shards",
        type=int,
        default=1,
        help="concurrent full-pass shards over the live page-ID space; "
        "1 keeps the historical single full pass",
    )
    parser.add_argument(
        "--tail-render-timeout-ms",
        type=int,
        default=300_000,
        help="one-shot deadline for pages that still miss the serving deadline alone",
    )
    parser.add_argument(
        "--freeze-writer-during-catch-up",
        action="store_true",
        help="pause the serving Deepwell across the final catch-up and link settle "
        "when the first verify is stale",
    )
    parser.add_argument(
        "--campaign-state-dir",
        type=Path,
        default=default_campaign_state_dir(),
        help="state directory for converged render-ahead campaign certificates",
    )
    parser.add_argument("--output-dir", type=Path, required=True)
    return parser.parse_args()


# A live wiki keeps taking edits while render-ahead runs. A page written
# after the cutoff has no valid ahead render yet, so verify would report it
# stale and fail the promotion. Render just those pages and verify again,
# a bounded number of times, before calling the run incomplete. A catch-up
# render can itself move the link graph, so the readers are settled again
# afterwards (see verify_with_catch_up).
CATCH_UP_ROUNDS = 3
PAUSE_QUIESCENCE_SAMPLE_SECONDS = 3
CATCH_UP_PAUSE_TIMEOUT_SECONDS = 600

# A writer backend the pause catches mid-transaction: it opened its
# transaction before the pause and its state has not changed since, so it
# cannot finish until the pause lifts, and it holds a granted write lock
# a catch-up render could block on. This query feeds a diagnostic only.
# A controlled rehearsal on 2026-12-01 proved the serving writer always
# has one to three such transactions in flight (ordinary request
# transactions sitting idle in transaction for seconds while their
# handler works), so a pause with none caught does not exist on a live
# service: the clean-pause cycling built on this query in PRs #4223 and
# #4226 could never converge and failed runs 20261201f and 20261201g
# safely but inevitably. The freeze therefore no longer gates on this
# set; the watchdog bound is what keeps a deadlock from holding the
# pause (see deepwell_paused_for_catch_up), and this set is logged so a
# segment failure can be attributed afterwards.
INFLIGHT_WRITER_QUERY = """
select pid, xact_start from pg_stat_activity activity
where activity.datname = current_database()
  and activity.pid <> pg_backend_pid()
  and activity.state <> 'idle'
  and activity.xact_start is not null
  and activity.state_change <= %s
  and exists (
      select 1 from pg_locks locks
      where locks.pid = activity.pid
        and locks.granted
        and (locks.locktype = 'tuple'
             or locks.mode in (
                 'RowExclusiveLock', 'RowShareLock',
                 'ShareUpdateExclusiveLock', 'ShareLock',
                 'ShareRowExclusiveLock', 'ExclusiveLock',
                 'AccessExclusiveLock')))
"""


def log_inflight_writer_backends(database_container: str, paused_at: str) -> None:
    """Log the writer transactions the pause caught, for attribution.

    Diagnostic only: it never gates the segment, and any failure to run
    it is swallowed so the freeze proceeds exactly as it would without
    the log line.
    """
    try:
        rows = psql(
            database_container, INFLIGHT_WRITER_QUERY % f"'{paused_at}'::timestamptz"
        )
        pairs = []
        for line in rows.splitlines():
            if line.strip():
                pid, _, xact_start = line.partition("|")
                pairs.append((int(pid), xact_start))
        if not pairs:
            print("catch-up pause caught no writer transaction in flight", flush=True)
            return
        print(
            f"catch-up pause caught writer transactions in flight: {pairs}",
            flush=True,
        )
        print(
            psql(
                database_container,
                "select pid, state, now() - xact_start, left(query, 120) "
                "from pg_stat_activity where pid in ("
                + ", ".join(str(pid) for pid, _ in pairs)
                + ")",
            ),
            flush=True,
        )
    except Exception:
        pass


def container_log_lines(container: str, since: datetime) -> int:
    result = subprocess.run(
        ["docker", "logs", "--since", since.strftime("%Y-%m-%dT%H:%M:%SZ"), container],
        capture_output=True,
        text=True,
        check=True,
    )
    return len(result.stdout.splitlines()) + len(result.stderr.splitlines())


def resume_and_verify(container: str) -> None:
    """Lift a catch-up pause and prove the writer is running again."""
    try:
        run("docker", "unpause", container)
    except subprocess.CalledProcessError:
        pass  # the pause watchdog may have lifted the pause first
    state = run(
        "docker", "inspect", "--format",
        "{{.State.Paused}} {{.State.Running}}", container,
    )
    if state.strip() != "false true":
        raise RuntimeError(
            f"{container} did not resume after the render-ahead catch-up pause: {state}"
        )


@contextlib.contextmanager
def deepwell_paused_for_catch_up(container: str, database_container: str):
    """Freeze the serving writer for one catch-up segment, then prove resume.

    The render containers join this container's network namespace, which
    persists across the pause; only the writer's processes stop. The
    pause is proven real by the writer's log going quiet, and the writer
    transactions it catches are logged for attribution (see
    INFLIGHT_WRITER_QUERY: a pause with none caught does not exist on a
    live service, so the segment does not wait for one). A watchdog
    thread lifts the pause at the deadline even if a render pass inside
    the segment hangs on a caught transaction's locks and never consults
    the cooperative deadline check: the freeze must never outlive its
    bound, which is what held the site for about 15 minutes in run
    20261201e. The finally path resumes on every exit and verifies the
    container is running and not paused before returning.
    """
    started = datetime.now(UTC)
    run("docker", "pause", container)
    deadline = time.monotonic() + CATCH_UP_PAUSE_TIMEOUT_SECONDS
    expired = threading.Event()
    cancel = threading.Event()

    def watchdog() -> None:
        if not cancel.wait(max(0.0, deadline - time.monotonic())):
            try:
                run("docker", "unpause", container)
            except Exception:
                pass
            expired.set()

    try:
        threading.Thread(target=watchdog, daemon=True).start()
        time.sleep(PAUSE_QUIESCENCE_SAMPLE_SECONDS)
        lines = container_log_lines(container, started)
        time.sleep(PAUSE_QUIESCENCE_SAMPLE_SECONDS)
        if container_log_lines(container, started) != lines:
            raise RuntimeError(
                f"{container} kept logging while paused for render-ahead catch-up"
            )
        paused_at = psql(database_container, "select now()")
        log_inflight_writer_backends(database_container, paused_at)

        def check_deadline():
            if time.monotonic() >= deadline:
                raise RuntimeError(
                    f"{container} catch-up pause exceeded "
                    f"{CATCH_UP_PAUSE_TIMEOUT_SECONDS} seconds"
                )

        yield check_deadline
    finally:
        cancel.set()
        resume_and_verify(container)
        print(
            f"{container} paused for render-ahead catch-up: "
            f"{started.isoformat()} .. {datetime.now(UTC).isoformat()}",
            flush=True,
        )
        if expired.is_set():
            raise RuntimeError(
                f"{container} catch-up pause exceeded "
                f"{CATCH_UP_PAUSE_TIMEOUT_SECONDS} seconds"
            )


def _catch_up(render, cutoff, snapshot, readers, rounds, final):
    links_before_catch_up: dict[str, str] | None = None
    caught_up_readers: set[int] = set()
    details: dict[str, object] = {"readers": set(readers), "links_before": None}
    for round_number in range(1, rounds + 1):
        if final["stale_without_valid_ahead"] == 0:
            break
        if snapshot is not None and links_before_catch_up is None:
            links_before_catch_up = snapshot("links-before-catch-up")
            details["links_before"] = links_before_catch_up
        summary = render(f"catch-up-{round_number}", cutoff)
        if snapshot is not None:
            caught_up_readers |= link_readers(summary)
            details["readers"] = set(readers) | caught_up_readers
        final = render(f"verify-{round_number}", cutoff, dry_run=True)
    if (
        snapshot is None
        or links_before_catch_up is None
        or final["stale_without_valid_ahead"] != 0
    ):
        return final, details
    changed = set(
        changed_pages(links_before_catch_up, snapshot("links-after-catch-up"))
    )
    known_readers = set(readers) | caught_up_readers
    details["readers"] = known_readers
    if not changed or not known_readers:
        return final, details
    _settle_link_readers(
        render,
        snapshot,
        known_readers,
        changed,
        pass_prefix="catch-up-",
        stage_prefix="catch-up-",
    )
    return render("verify-after-catch-up", cutoff, dry_run=True), details


def empty_mop_up() -> dict[str, object]:
    return {
        "attempted": 0,
        "recovered": 0,
        "still_blocked": 0,
        "render_attempts": 0,
        "page_ids": [],
        "recovered_page_ids": [],
        "still_blocked_page_ids": [],
        "other_failed_page_ids": [],
        "link_reader_page_ids": [],
        "rounds": [],
    }


def mop_up_lock_blocked(render, cutoff, page_ids, *, attempts: int = MOP_UP_ATTEMPTS_PER_PAGE):
    if attempts < 1:
        raise ValueError("the lock-blocked mop-up attempt budget must be positive")
    initial = sorted(set(page_ids))
    result = empty_mop_up()
    result["attempted"] = len(initial)
    result["page_ids"] = initial
    remaining = set(initial)
    recovered: set[int] = set()
    other_failed: set[int] = set()
    readers: set[int] = set()
    rounds: list[dict[str, object]] = []
    for round_number in range(1, attempts + 1):
        if not remaining:
            break
        requested = sorted(remaining)
        result["render_attempts"] = int(result["render_attempts"]) + len(requested)
        summary = render(f"mop-up-{round_number}", cutoff, requested, serial=True)
        failed = {int(page_id) for page_id in summary.get("failed_page_ids") or []}
        blocked = lock_blocked_pages(summary)
        readers |= link_readers(summary)
        round_recovered = set(requested) - failed
        recovered |= round_recovered
        still_blocked = set(requested) & failed & blocked
        round_other_failed = (set(requested) & failed) - blocked
        other_failed |= round_other_failed
        remaining = still_blocked
        rounds.append(
            {
                "round": round_number,
                "page_ids": requested,
                "recovered_page_ids": sorted(round_recovered),
                "still_blocked_page_ids": sorted(still_blocked),
                "other_failed_page_ids": sorted(round_other_failed),
                "failed_page_ids": sorted(failed),
            }
        )
    result["recovered"] = len(recovered)
    remaining -= recovered
    result["still_blocked"] = len(remaining)
    result["recovered_page_ids"] = sorted(recovered)
    result["still_blocked_page_ids"] = sorted(remaining)
    result["other_failed_page_ids"] = sorted(other_failed - recovered)
    result["link_reader_page_ids"] = sorted(readers)
    result["rounds"] = rounds
    return result


def verify_with_catch_up(
    render,
    cutoff,
    digests=None,
    timings=None,
    readers=(),
    rounds: int = CATCH_UP_ROUNDS,
    *,
    freeze_writer: bool = False,
    deepwell_container: str | None = None,
    database_container: str | None = None,
) -> dict[str, object]:
    """Verify the whole site, rendering pages written during the run first.

    When `digests` is given, the catch-up renders are bracketed by link
    digests: an edit caught up here can move the link graph after the main
    pass's readers already settled, leaving those readers with a stale link
    view. If any digest moved, the known readers (`readers` from the main
    pass plus any the catch-up renders report) render again until the graph
    settles, and a final verify confirms the settle left nothing stale
    (#2738). Without `digests` the historical behavior is kept.

    With `freeze_writer`, a first verify that still finds stale pages pauses
    `deepwell_container` for every catch-up round and the link settle that
    follows. The container's network namespace survives the pause, so render
    containers can still reach the database. A clean first verify never
    pauses. Without the flag the historical always-live behavior is kept.
    """
    final = render("verify", cutoff, dry_run=True)
    live_render = render
    frozen = False
    lock_blocked: set[int] = set()
    with contextlib.ExitStack() as stack:
        if freeze_writer and final["stale_without_valid_ahead"] > 0:
            if not deepwell_container:
                raise ValueError("freezing the writer needs a Deepwell container")
            if not database_container:
                raise ValueError("freezing the writer needs a database container")
            check = stack.enter_context(
                deepwell_paused_for_catch_up(deepwell_container, database_container)
            )
            frozen = True

            original_render = render
            original_digests = digests

            def frozen_render(*args, **kwargs):
                check()
                summary = original_render(*args, **kwargs)
                if not kwargs.get("dry_run", False):
                    lock_blocked.update(lock_blocked_pages(summary))
                return summary

            render = frozen_render
            if original_digests is not None:
                def frozen_digests():
                    check()
                    return original_digests()

                digests = frozen_digests
        snapshot = _digest_snapshot(digests, timings) if digests is not None else None
        final, catch_up = _catch_up(render, cutoff, snapshot, readers, rounds, final)

    mop_up = empty_mop_up()
    if frozen and lock_blocked:
        mop_up = mop_up_lock_blocked(live_render, cutoff, sorted(lock_blocked))
        if snapshot is not None and catch_up.get("links_before") is not None:
            changed = set(
                changed_pages(
                    catch_up["links_before"], snapshot("links-after-lock-mop-up")
                )
            )
            known_readers = set(catch_up.get("readers") or ()) | set(
                mop_up["link_reader_page_ids"]
            )
            if changed and known_readers:
                _settle_link_readers(
                    live_render,
                    snapshot,
                    known_readers,
                    changed,
                    pass_prefix="mop-up-",
                    stage_prefix="mop-up-",
                )
        final = live_render("verify-after-lock-mop-up", cutoff, dry_run=True)
    final = dict(final)
    final["mop_up"] = mop_up
    cumulative_readers = set(catch_up.get("readers") or ()) | set(
        mop_up.get("link_reader_page_ids") or []
    )
    final["cumulative_link_reader_page_ids"] = sorted(cumulative_readers)
    return final


def main() -> int:
    args = parse_args()
    if min(args.concurrency, args.render_concurrency, args.batch_size, args.tail_render_timeout_ms, args.shards) < 1:
        raise ValueError("numeric options must be positive")
    image_id = image_identity(args.image)
    args.output_dir.mkdir(mode=0o700, parents=True, exist_ok=False)
    started_at = datetime.now(UTC)
    started = time.monotonic()

    inspected = container_inspect(args.deepwell_container)
    serving_image_id = str(inspected.get("Image"))
    if serving_image_id == image_id:
        raise ValueError("the serving Deepwell already runs the render-ahead image")
    environment = runtime_environment(inspected)
    config_source = config_mount(inspected)

    migration = run("docker", "run", "--rm", "--entrypoint", "cat", image_id, MIGRATION_PATH)
    require_idempotent_migration(migration)
    psql(args.database_container, migration)

    base_config_text = Path(config_source).read_text(encoding="utf-8")
    with tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", prefix="render-ahead-serving.", suffix=".toml", delete=False
    ) as serving_file:
        serving_file.write(
            config_for_render_ahead(base_config_text, render_concurrency=args.render_concurrency)
        )
    os.chmod(serving_file.name, 0o644)
    serving_config = serving_file.name

    with tempfile.NamedTemporaryFile(
        "w", encoding="utf-8", prefix="render-ahead-config.", suffix=".toml", delete=False
    ) as config_file:
        config_file.write(
            config_for_render_ahead(
                base_config_text,
                timeout_ms=args.tail_render_timeout_ms,
                render_concurrency=args.render_concurrency,
            )
        )
    os.chmod(config_file.name, 0o644)
    extended_config = config_file.name

    passes: list[dict[str, object]] = []

    def render(name, cutoff, pages=None, *, serial=False, extended=False, dry_run=False):
        settings = render_ahead_settings(
            1 if serial else args.concurrency, args.batch_size, cutoff, pages, dry_run
        )
        if not dry_run and priority:
            settings["DEEPWELL_RENDER_AHEAD_PRIORITY"] = ",".join(map(str, priority))
        pass_started = time.monotonic()
        summary = render_pass(
            image_id,
            args.deepwell_container,
            extended_config if extended else serving_config,
            environment,
            settings,
            args.output_dir / f"{name}.log",
        )
        record_pass(passes, name, settings, extended, time.monotonic() - pass_started, summary)
        return summary

    # Shard the full pass only: reader rounds, deadline tail retries, and
    # the dry-run verify address explicit page lists or the whole site, so
    # they keep the single-invocation path. With one shard the wrapper below
    # is never installed and the run is the historical single full pass.
    chunks = (
        split_shards(live_page_ids(args.database_container), args.shards)
        if args.shards > 1
        else []
    )

    def settle_render(name, cutoff, pages=None, *, serial=False, extended=False, dry_run=False):
        if pages is None and not dry_run and len(chunks) > 1:
            return render_full_sharded(render, name, cutoff, chunks)
        return render(name, cutoff, pages, serial=serial, extended=extended, dry_run=dry_run)

    digest_timings: list[dict[str, float]] = []
    try:
        with campaign_lock(args.campaign_state_dir):
            priority = read_priority(args.campaign_state_dir)
            # The probe names the image's generator and the rows visible without
            # a run-local cutoff. It renders nothing, so it cannot make a failed
            # or interrupted campaign look converged.
            probe = render("precheck", None, dry_run=True)
            compiled_generator = str(probe["compiled_generator"])
            certificate = read_campaign_certificate(
                args.campaign_state_dir, compiled_generator
            )
            certified_readers = (
                [int(page_id) for page_id in certificate["link_reader_page_ids"]]
                if certificate is not None
                else []
            )
            # From this point any uncertified row this run leaves behind is
            # unreachable: either the run proves a new converged campaign and
            # replaces the certificate, or the next run starts cold.
            invalidate_campaign_certificate(args.campaign_state_dir, compiled_generator)
            # Without a certificate keep the historical run-local cutoff. With
            # one, the database's per-revision validity predicate selects only
            # the delta; the certificate contributes the link-reader provenance
            # the database does not store.
            cutoff = None if certificate is not None else utc_now()
            readers, nondeterministic = render_until_links_settle(
                settle_render,
                lambda: link_digests(args.database_container),
                cutoff,
                digest_timings,
                known_readers=certified_readers,
            )
            # Verify the whole site, not just the last pass's pages, after
            # catching up on pages written while the run was in progress.
            final = verify_with_catch_up(
                render,
                cutoff,
                digests=lambda: link_digests(args.database_container),
                timings=digest_timings,
                readers=readers,
                freeze_writer=args.freeze_writer_during_catch_up,
                deepwell_container=args.deepwell_container,
                database_container=args.database_container,
            )
            cumulative_readers = [
                int(page_id) for page_id in final["cumulative_link_reader_page_ids"]
            ]
            certificate_path = None
            if final["stale_without_valid_ahead"] == 0:
                save_priority(args.campaign_state_dir, passes)
                certificate_path = str(
                    write_campaign_certificate(
                        args.campaign_state_dir,
                        {
                            "schema": CAMPAIGN_SCHEMA,
                            "status": "pass",
                            "compiled_generator": compiled_generator,
                            "stale_without_valid_ahead": 0,
                            "render_image_id": image_id,
                            "started_at": started_at.isoformat(),
                            "completed_at": datetime.now(UTC).isoformat(),
                            "link_reader_page_ids": cumulative_readers,
                        },
                    )
                )
    finally:
        for path in (serving_config, extended_config):
            if os.path.exists(path):
                os.unlink(path)
    summary = {
        "schema": SUMMARY_SCHEMA,
        "status": "pass" if final["stale_without_valid_ahead"] == 0 else "incomplete",
        "started_at": started_at.isoformat(),
        "completed_at": datetime.now(UTC).isoformat(),
        "duration_seconds": time.monotonic() - started,
        "render_image_id": image_id,
        "serving_image_id": serving_image_id,
        "compiled_generator": final["compiled_generator"],
        "deepwell_container": args.deepwell_container,
        "database_container": args.database_container,
        "migration_sha256": hashlib.sha256(migration.encode()).hexdigest(),
        "tail_render_timeout_ms": args.tail_render_timeout_ms,
        "shards": args.shards,
        "passes": passes,
        "link_digest_timings": digest_timings,
        "unrendered_page_ids": [],
        "link_reader_page_ids": cumulative_readers,
        "nondeterministic_link_page_ids": nondeterministic,
        "stale_without_valid_ahead": final["stale_without_valid_ahead"],
        "mop_up": final["mop_up"],
        "reused_certified_campaign": certificate is not None,
        "precheck_stale_without_valid_ahead": probe["stale_without_valid_ahead"],
        "campaign_certificate": certificate_path,
    }
    summary_path = args.output_dir / "render-ahead-summary.json"
    with summary_path.open("x", encoding="utf-8") as output:
        json.dump(summary, output, indent=2, sort_keys=True)
        output.write("\n")
    print(
        json.dumps(
            {
                key: summary[key]
                for key in ("status", "duration_seconds", "stale_without_valid_ahead")
            }
        )
    )
    return 0 if summary["status"] == "pass" else 1


if __name__ == "__main__":
    raise SystemExit(main())
