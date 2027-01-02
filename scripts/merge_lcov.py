#!/usr/bin/env python3
"""Merge LCOV files by summing DA hit counts per (SF, line)."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path


def parse_lcov(path: Path) -> dict[str, dict[int, int]]:
    records: dict[str, dict[int, int]] = {}
    current: str | None = None
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        if raw_line.startswith("SF:"):
            current = raw_line[3:]
            records.setdefault(current, {})
        elif raw_line.startswith("DA:"):
            if current is None:
                raise ValueError(f"{path}: DA record before SF")
            parts = raw_line[3:].split(",")
            if len(parts) < 2:
                raise ValueError(f"{path}: malformed DA record: {raw_line}")
            line_no = int(parts[0])
            hits = int(parts[1])
            file_lines = records[current]
            file_lines[line_no] = file_lines.get(line_no, 0) + hits
        elif raw_line == "end_of_record":
            if current is None:
                raise ValueError(f"{path}: end_of_record without SF")
            current = None
    if current is not None:
        raise ValueError(f"{path}: missing end_of_record for {current}")
    if not records:
        raise ValueError(f"{path}: no SF records found")
    return records


def merge_lcov_files(paths: list[Path]) -> dict[str, dict[int, int]]:
    merged: dict[str, dict[int, int]] = {}
    for path in paths:
        for source_file, line_hits in parse_lcov(path).items():
            dest = merged.setdefault(source_file, {})
            for line_no, hits in line_hits.items():
                dest[line_no] = dest.get(line_no, 0) + hits
    return merged


def write_lcov(merged: dict[str, dict[int, int]], output: Path) -> tuple[int, int, int]:
    total_found = 0
    total_hit = 0
    lines: list[str] = []
    for source_file in sorted(merged):
        file_hits = merged[source_file]
        lines.append("TN:")
        lines.append(f"SF:{source_file}")
        found = len(file_hits)
        hit = 0
        for line_no in sorted(file_hits):
            count = file_hits[line_no]
            lines.append(f"DA:{line_no},{count}")
            if count > 0:
                hit += 1
        lines.append(f"LF:{found}")
        lines.append(f"LH:{hit}")
        lines.append("end_of_record")
        total_found += found
        total_hit += hit
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return len(merged), total_hit, total_found


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path, help="Output LCOV path")
    parser.add_argument("inputs", nargs="+", type=Path, help="Input LCOV shard files")
    args = parser.parse_args(argv)
    try:
        merged = merge_lcov_files(args.inputs)
        files, hit, found = write_lcov(merged, args.output)
    except (OSError, ValueError) as exc:
        print(f"merge_lcov: {exc}", file=sys.stderr)
        return 1
    print(f"merge_lcov: merged {len(args.inputs)} shard(s) into {files} file(s), {hit}/{found} lines hit")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
