#!/usr/bin/env python3
"""Import Wikidot pages from a WikiComma dump into Deepwell via ImportService."""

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
    load_pages_from_directory,
    resolve_dump_path,
)


def build_argparser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="import_wikidot_pages",
        description="Import Wikidot pages from a WikiComma dump into Deepwell.",
    )
    parser.add_argument(
        "-d", "--debug", action="store_true", help="Enable debug logging"
    )
    parser.add_argument("-H", "--host", default="localhost", help="Deepwell host")
    parser.add_argument("-p", "--port", default=2747, type=int, help="Deepwell port")
    parser.add_argument("--token", default=None, help="Deepwell RPC bearer token")
    parser.add_argument(
        "--site-id", required=True, type=int, help="Target Wikidot site ID"
    )
    parser.add_argument(
        "--slug",
        action="append",
        default=[],
        help="Only import pages matching these slugs (repeatable)",
    )
    parser.add_argument("--offset", default=0, type=int, help="Skip the first N pages")
    parser.add_argument(
        "--limit", default=None, type=int, help="Import at most N pages"
    )
    parser.add_argument(
        "--importer-ip-address",
        default="127.0.0.255",
        help="IP address recorded for import audit entries",
    )
    parser.add_argument(
        "--checkpoint",
        type=Path,
        default=None,
        help="Optional JSON checkpoint file for resuming interrupted imports",
    )
    parser.add_argument(
        "--per-revision-rpc",
        action="store_true",
        help="Use separate import_wikidot_page / import_wikidot_page_revision RPCs instead of bundled import_wikidot_wikicomma_page",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Validate dump and print summary without sending RPC writes",
    )
    parser.add_argument(
        "--sync-corpus-cmd",
        default=os.environ.get("SCP_CORPUS_SYNC_CMD"),
        help="Optional post-import command to project updated pages into the translation corpus (defaults to $SCP_CORPUS_SYNC_CMD)",
    )
    parser.add_argument(
        "dump_path",
        type=Path,
        help="Path to a WikiComma dump directory or tar archive",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_argparser().parse_args(argv)
    logger = setup_logging(args.debug)

    dump_dir, cleanup_dir = resolve_dump_path(args.dump_path)
    try:
        pages = list(
            load_pages_from_directory(
                dump_dir,
                site_id=args.site_id,
                ip_address=args.importer_ip_address,
            )
        )
        if args.slug:
            wanted = set(args.slug)
            pages = [bundle for bundle in pages if bundle.page.slug in wanted]
        if args.offset > 0:
            pages = pages[args.offset :]
        if args.limit is not None:
            pages = pages[: args.limit]

        completed_slugs: set[str] = set()
        if args.checkpoint is not None and args.checkpoint.is_file():
            with args.checkpoint.open("r", encoding="utf-8") as stream:
                completed_slugs = set(json.load(stream).get("completed_slugs", []))

        deepwell = Deepwell(args.host, args.port, token=args.token)
        importer = WikicommaSiteImporter(
            deepwell,
            ip_address=args.importer_ip_address,
            use_bundled_page_rpc=not args.per_revision_rpc,
        )
        report = importer.import_pages(
            pages,
            dry_run=args.dry_run,
            completed_slugs=completed_slugs,
            checkpoint_path=args.checkpoint,
        )
        logger.info(
            "Finished page import: %s", json.dumps(asdict(report), sort_keys=True)
        )
        print(json.dumps(asdict(report), sort_keys=True))
        if not args.dry_run and args.sync_corpus_cmd:
            cmd = shlex.split(args.sync_corpus_cmd)
            logger.info("Running post-import corpus sync hook: %s", cmd)
            subprocess.run(cmd, check=True)
        return 0
    finally:
        if cleanup_dir is not None:
            cleanup_dir.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
