#!/usr/bin/env python3
"""Merge LCOV files by summing line, function, and branch hit counts per file."""

from __future__ import annotations

import argparse
import sys
from dataclasses import dataclass, field
from pathlib import Path


@dataclass
class FunctionRecord:
    line: int | None = None
    hits: int = 0


@dataclass
class FileRecord:
    lines: dict[int, int] = field(default_factory=dict)
    functions: dict[str, FunctionRecord] = field(default_factory=dict)
    branches: dict[tuple[int, int, int], int | None] = field(default_factory=dict)


def _parse_function_definition(path: Path, raw_line: str) -> tuple[int, str]:
    line_text, separator, name = raw_line[3:].partition(",")
    if not separator or not name:
        raise ValueError(f"{path}: malformed FN record: {raw_line}")
    try:
        line_no = int(line_text)
    except ValueError as exc:
        raise ValueError(f"{path}: malformed FN record: {raw_line}") from exc
    return line_no, name


def _parse_function_hits(path: Path, raw_line: str) -> tuple[int, str]:
    count_text, separator, name = raw_line[5:].partition(",")
    if not separator or not name:
        raise ValueError(f"{path}: malformed FNDA record: {raw_line}")
    try:
        hits = int(count_text)
    except ValueError as exc:
        raise ValueError(f"{path}: malformed FNDA record: {raw_line}") from exc
    return hits, name


def _parse_branch(path: Path, raw_line: str) -> tuple[tuple[int, int, int], int | None]:
    parts = raw_line[5:].split(",")
    if len(parts) != 4:
        raise ValueError(f"{path}: malformed BRDA record: {raw_line}")
    try:
        line_no = int(parts[0])
        block = int(parts[1])
        branch = int(parts[2])
        taken = None if parts[3] == "-" else int(parts[3])
    except ValueError as exc:
        raise ValueError(f"{path}: malformed BRDA record: {raw_line}") from exc
    return (line_no, block, branch), taken


def _merge_branch_taken(existing: int | None, incoming: int | None) -> int | None:
    if incoming is None:
        return existing
    if existing is None:
        return incoming
    return existing + incoming


def parse_lcov(path: Path) -> dict[str, FileRecord]:
    records: dict[str, FileRecord] = {}
    current: FileRecord | None = None
    current_name: str | None = None
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        if raw_line.startswith("SF:"):
            if current is not None:
                raise ValueError(f"{path}: missing end_of_record for {current_name}")
            current_name = raw_line[3:]
            current = records.setdefault(current_name, FileRecord())
        elif raw_line.startswith("FN:"):
            if current is None:
                raise ValueError(f"{path}: FN record before SF")
            line_no, name = _parse_function_definition(path, raw_line)
            function = current.functions.setdefault(name, FunctionRecord())
            if function.line is not None and function.line != line_no:
                raise ValueError(
                    f"{path}: conflicting FN line for {name}: {function.line} != {line_no}"
                )
            function.line = line_no
        elif raw_line.startswith("FNDA:"):
            if current is None:
                raise ValueError(f"{path}: FNDA record before SF")
            hits, name = _parse_function_hits(path, raw_line)
            current.functions.setdefault(name, FunctionRecord()).hits += hits
        elif raw_line.startswith("DA:"):
            if current is None:
                raise ValueError(f"{path}: DA record before SF")
            parts = raw_line[3:].split(",")
            if len(parts) < 2:
                raise ValueError(f"{path}: malformed DA record: {raw_line}")
            try:
                line_no = int(parts[0])
                hits = int(parts[1])
            except ValueError as exc:
                raise ValueError(f"{path}: malformed DA record: {raw_line}") from exc
            file_lines = current.lines
            file_lines[line_no] = file_lines.get(line_no, 0) + hits
        elif raw_line.startswith("BRDA:"):
            if current is None:
                raise ValueError(f"{path}: BRDA record before SF")
            key, taken = _parse_branch(path, raw_line)
            current.branches[key] = _merge_branch_taken(current.branches.get(key), taken)
        elif raw_line == "end_of_record":
            if current is None:
                raise ValueError(f"{path}: end_of_record without SF")
            current = None
            current_name = None
    if current is not None:
        raise ValueError(f"{path}: missing end_of_record for {current_name}")
    if not records:
        raise ValueError(f"{path}: no SF records found")
    return records


def merge_lcov_files(paths: list[Path]) -> dict[str, FileRecord]:
    merged: dict[str, FileRecord] = {}
    for path in paths:
        for source_file, record in parse_lcov(path).items():
            dest = merged.setdefault(source_file, FileRecord())
            for line_no, hits in record.lines.items():
                dest.lines[line_no] = dest.lines.get(line_no, 0) + hits
            for name, function in record.functions.items():
                target = dest.functions.setdefault(name, FunctionRecord())
                if target.line is not None and function.line is not None and target.line != function.line:
                    raise ValueError(
                        f"{path}: conflicting FN line for {name}: {target.line} != {function.line}"
                    )
                if target.line is None:
                    target.line = function.line
                target.hits += function.hits
            for key, taken in record.branches.items():
                dest.branches[key] = _merge_branch_taken(dest.branches.get(key), taken)
    return merged


def write_lcov(merged: dict[str, FileRecord], output: Path) -> tuple[int, int, int]:
    total_found = 0
    total_hit = 0
    lines: list[str] = []
    for source_file in sorted(merged):
        record = merged[source_file]
        lines.append("TN:")
        lines.append(f"SF:{source_file}")
        function_names = sorted(record.functions)
        for name in function_names:
            function = record.functions[name]
            if function.line is not None:
                lines.append(f"FN:{function.line},{name}")
        for name in function_names:
            lines.append(f"FNDA:{record.functions[name].hits},{name}")
        defined = [function for function in record.functions.values() if function.line is not None]
        lines.append(f"FNF:{len(defined)}")
        lines.append(f"FNH:{sum(1 for function in defined if function.hits > 0)}")
        found = len(record.lines)
        hit = 0
        for line_no in sorted(record.lines):
            count = record.lines[line_no]
            lines.append(f"DA:{line_no},{count}")
            if count > 0:
                hit += 1
        branch_keys = sorted(record.branches)
        for line_no, block, branch in branch_keys:
            taken = record.branches[(line_no, block, branch)]
            taken_text = "-" if taken is None else str(taken)
            lines.append(f"BRDA:{line_no},{block},{branch},{taken_text}")
        branch_hit = sum(
            1 for key in branch_keys if record.branches[key] is not None and record.branches[key] > 0
        )
        lines.append(f"BRF:{len(branch_keys)}")
        lines.append(f"BRH:{branch_hit}")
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
