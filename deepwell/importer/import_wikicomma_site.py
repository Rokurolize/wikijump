#!/usr/bin/env python3
"""Import a complete WikiComma dumped site into Deepwell."""

from __future__ import annotations

import argparse
import json
from dataclasses import asdict
from pathlib import Path

from deepwell_common import Deepwell
from log_common import setup_logging
from wikicomma import WikicommaSiteImporter, load_site_dump, resolve_dump_path


def build_argparser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="import_wikicomma_site",
        description="Import a complete WikiComma dumped site into Deepwell.",
    )
    parser.add_argument(
        "-d", "--debug", action="store_true", help="Enable debug logging"
    )
    parser.add_argument("-H", "--host", default="localhost", help="Deepwell host")
    parser.add_argument("-p", "--port", default=2747, type=int, help="Deepwell port")
    parser.add_argument("--token", default=None, help="Deepwell RPC bearer token")
    parser.add_argument(
        "--importer-user-id",
        default=-2,
        type=int,
        help="User ID associated with import operations",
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
        help="Optional JSON checkpoint file for resuming interrupted site imports",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Validate site dump and print summary without sending RPC writes",
    )
    parser.add_argument(
        "dump_path",
        type=Path,
        help="Path to a WikiComma site dump directory or tar archive",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_argparser().parse_args(argv)
    logger = setup_logging(args.debug)

    dump_dir, cleanup_dir = resolve_dump_path(args.dump_path)
    try:
        dump = load_site_dump(
            dump_dir,
            importing_user_id=args.importer_user_id,
            ip_address=args.importer_ip_address,
        )
        deepwell = Deepwell(args.host, args.port, token=args.token)
        importer = WikicommaSiteImporter(
            deepwell,
            ip_address=args.importer_ip_address,
        )
        report = importer.import_site_dump(
            dump,
            dry_run=args.dry_run,
            checkpoint_path=args.checkpoint,
        )
        logger.info(
            "Finished site import: %s", json.dumps(asdict(report), sort_keys=True)
        )
        print(json.dumps(asdict(report), sort_keys=True))
        return 0
    finally:
        if cleanup_dir is not None:
            cleanup_dir.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
