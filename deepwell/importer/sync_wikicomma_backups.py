#!/usr/bin/env python3
"""Incrementally synchronize WikiComma backups using SHA-256 manifests."""

from __future__ import annotations

import argparse
import json
import os
import shlex
import subprocess
from dataclasses import asdict
from pathlib import Path

from deepwell_common import Deepwell
from log_common import setup_logging
from wikicomma import (
    WikicommaSiteImporter,
    load_site_dump,
    resolve_dump_path,
    sync_wikicomma_backup,
)


def build_argparser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="sync_wikicomma_backups",
        description="Incrementally sync WikiComma backup dumps with SHA-256 verification.",
    )
    parser.add_argument(
        "-d", "--debug", action="store_true", help="Enable debug logging"
    )
    parser.add_argument(
        "--prune",
        action="store_true",
        help="Delete files in target_dir that no longer exist in source_path",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Compute sync diff without modifying target_dir or Deepwell",
    )
    parser.add_argument(
        "--apply-to-deepwell",
        action="store_true",
        help="Push added and updated pages in the synced delta to Deepwell",
    )
    parser.add_argument("-H", "--host", default="localhost", help="Deepwell host")
    parser.add_argument("-p", "--port", default=2747, type=int, help="Deepwell port")
    parser.add_argument("--token", default=None, help="Deepwell RPC bearer token")
    parser.add_argument(
        "--importer-ip-address",
        default="127.0.0.255",
        help="IP address recorded for import audit entries",
    )
    parser.add_argument(
        "--sync-corpus-cmd",
        default=os.environ.get("SCP_CORPUS_SYNC_CMD"),
        help="Optional post-import command to project updated pages into the translation corpus (defaults to $SCP_CORPUS_SYNC_CMD)",
    )
    parser.add_argument(
        "source_path",
        type=Path,
        help="Source WikiComma backup directory or tar archive",
    )
    parser.add_argument(
        "target_dir",
        type=Path,
        help="Local synchronized mirror directory",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_argparser().parse_args(argv)
    logger = setup_logging(args.debug)

    source_dir, cleanup_dir = resolve_dump_path(args.source_path)
    try:
        diff = sync_wikicomma_backup(
            source_dir,
            args.target_dir,
            prune=args.prune,
            dry_run=args.dry_run,
        )
        result: dict[str, object] = {
            "added": diff.added,
            "updated": diff.updated,
            "removed": diff.removed,
            "unchanged": diff.unchanged,
            "dry_run": args.dry_run,
        }

        if args.apply_to_deepwell and not args.dry_run and not diff.is_empty:
            changed_paths = set(diff.added + diff.updated)
            dump = load_site_dump(
                args.target_dir,
                ip_address=args.importer_ip_address,
            )
            changed_slugs = {
                Path(rel).stem
                for rel in changed_paths
                if rel.startswith("pages/") and rel.endswith(".json")
            }
            deepwell = Deepwell(args.host, args.port, token=args.token)
            importer = WikicommaSiteImporter(
                deepwell,
                ip_address=args.importer_ip_address,
            )
            if (
                "site.json" in changed_paths
                or "users.json" in changed_paths
                or "roster.json" in changed_paths
            ):
                report = importer.import_site_dump(dump)
            else:
                filtered_pages = [
                    bundle for bundle in dump.pages if bundle.page.slug in changed_slugs
                ]
                report = importer.import_pages(filtered_pages)
            result["deepwell_import"] = asdict(report)

        logger.info(
            "WikiComma backup sync complete: %s", json.dumps(result, sort_keys=True)
        )
        print(json.dumps(result, sort_keys=True))
        if not args.dry_run and args.apply_to_deepwell and args.sync_corpus_cmd:
            cmd = shlex.split(args.sync_corpus_cmd)
            logger.info("Running post-import corpus sync hook: %s", cmd)
            subprocess.run(cmd, check=True)
        return 0
    finally:
        if cleanup_dir is not None:
            cleanup_dir.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
