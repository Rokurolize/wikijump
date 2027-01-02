#!/usr/bin/env python3
import argparse
import posixpath
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

CLOSING_DELIMITER_LINE = re.compile(r"[}),;]*[})][}),;]*")
EMPTY_OPEN_SUFFIXES = ("{", "(", "[", "=>")


def _strip_rust_comments(text):
    out = []
    i = 0
    n = len(text)
    block_depth = 0
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                i += 2
            else:
                if ch == "\n":
                    out.append("\n")
                i += 1
            continue
        if ch == "/" and nxt == "/":
            while i < n and text[i] != "\n":
                i += 1
            continue
        if ch == "/" and nxt == "*":
            block_depth = 1
            i += 2
            continue
        if ch == "r" and nxt in ('"', "#"):
            j = i + 1
            while j < n and text[j] == "#":
                j += 1
            if j < n and text[j] == '"':
                hashes = j - (i + 1)
                closing = '"' + ("#" * hashes)
                end = text.find(closing, j + 1)
                stop = n if end == -1 else end + len(closing)
                out.append(text[i:stop])
                i = stop
                continue
        if ch == '"':
            out.append(ch)
            i += 1
            while i < n:
                c = text[i]
                out.append(c)
                i += 1
                if c == "\\" and i < n:
                    out.append(text[i])
                    i += 1
                elif c == '"':
                    break
            continue
        if ch == "'":
            if nxt == "\\" and i + 2 < n:
                end = text.find("'", i + 2)
                if end != -1 and end - i <= 10:
                    out.append(text[i : end + 1])
                    i = end + 1
                    continue
            elif i + 2 < n and text[i + 2] == "'" and nxt not in ("\n", "\r"):
                out.append(text[i : i + 3])
                i += 3
                continue
        out.append(ch)
        i += 1
    return "".join(out)


def _previous_code_line(stripped_source, line_no):
    for idx in range(line_no - 2, -1, -1):
        stripped = stripped_source[idx].strip()
        if stripped:
            return stripped
    return None


def _rate(covered, valid):
    if valid == 0:
        return "0"
    return repr(covered / valid)


def _parse_condition_coverage(value):
    match = re.search(r"\((\d+)/(\d+)\)", value or "")
    if not match:
        return 0, 0
    return int(match.group(1)), int(match.group(2))


def _resolve_source_path(filename, repo_root, sources):
    normalized = posixpath.normpath(filename.strip().replace("\\", "/"))
    if not normalized.endswith(".rs"):
        return None
    repo_posix = repo_root.as_posix().rstrip("/") + "/"
    if normalized.startswith(repo_posix):
        candidate = repo_root / normalized[len(repo_posix):]
        return candidate if candidate.is_file() else None
    if normalized.startswith("/"):
        candidate = Path(normalized)
        return candidate if candidate.is_file() else None
    candidate = repo_root / normalized
    if candidate.is_file():
        return candidate
    for source in sources:
        alt = Path(source) / normalized
        if alt.is_file():
            return alt
    return None


def _removable_lines(source_path):
    raw_text = source_path.read_text(encoding="utf-8")
    source = raw_text.split("\n")
    stripped_source = _strip_rust_comments(raw_text).split("\n")
    removable = set()
    for line_no, line in enumerate(source, 1):
        if not CLOSING_DELIMITER_LINE.fullmatch(line.strip()):
            continue
        prev = _previous_code_line(stripped_source, line_no)
        if prev is None or prev.endswith(EMPTY_OPEN_SUFFIXES):
            continue
        removable.add(line_no)
    return removable


def _line_counts(lines_el):
    lv = lc = bv = bc = 0
    if lines_el is None:
        return lv, lc, bv, bc
    for line_el in lines_el.findall("line"):
        lv += 1
        if int(line_el.get("hits", "0")) > 0:
            lc += 1
        if line_el.get("branch") == "true":
            covered, total = _parse_condition_coverage(line_el.get("condition-coverage", ""))
            bc += covered
            bv += total
    return lv, lc, bv, bc


def strip_cobertura(xml_path, repo_root):
    root_dir = Path(repo_root).resolve()
    xml_file = Path(xml_path)
    tree = ET.parse(xml_file)
    root = tree.getroot()
    if root.tag != "coverage":
        raise ValueError(f"{xml_file}: unexpected Cobertura root element: {root.tag}")

    sources = [el.text.strip() for el in root.findall("./sources/source") if el.text and el.text.strip()]
    removed = 0
    total_lv = total_lc = total_bv = total_bc = 0
    cache = {}

    for pkg in root.findall("./packages/package"):
        pkg_lv = pkg_lc = pkg_bv = pkg_bc = 0
        for cls in pkg.findall("./classes/class"):
            filename = cls.get("filename", "")
            source_path = _resolve_source_path(filename, root_dir, sources)
            removable = set()
            if source_path is not None:
                if source_path not in cache:
                    cache[source_path] = _removable_lines(source_path)
                removable = cache[source_path]
            lines_el = cls.find("lines")
            if lines_el is not None and removable:
                for line_el in list(lines_el.findall("line")):
                    line_no = int(line_el.get("number", "0"))
                    if line_no in removable:
                        lines_el.remove(line_el)
                        removed += 1
            methods_el = cls.find("methods")
            if methods_el is not None:
                for method in methods_el.findall("method"):
                    m_lines = method.find("lines")
                    if m_lines is not None and removable:
                        for line_el in list(m_lines.findall("line")):
                            if int(line_el.get("number", "0")) in removable:
                                m_lines.remove(line_el)
                    mlv, mlc, mbv, mbc = _line_counts(m_lines)
                    if m_lines is not None:
                        method.set("line-rate", _rate(mlc, mlv))
                        method.set("branch-rate", _rate(mbc, mbv))
            clv, clc, cbv, cbc = _line_counts(lines_el)
            cls.set("line-rate", _rate(clc, clv))
            cls.set("branch-rate", _rate(cbc, cbv))
            pkg_lv += clv
            pkg_lc += clc
            pkg_bv += cbv
            pkg_bc += cbc
        pkg.set("line-rate", _rate(pkg_lc, pkg_lv))
        pkg.set("branch-rate", _rate(pkg_bc, pkg_bv))
        total_lv += pkg_lv
        total_lc += pkg_lc
        total_bv += pkg_bv
        total_bc += pkg_bc

    root.set("lines-valid", str(total_lv))
    root.set("lines-covered", str(total_lc))
    root.set("line-rate", _rate(total_lc, total_lv))
    root.set("branches-valid", str(total_bv))
    root.set("branches-covered", str(total_bc))
    root.set("branch-rate", _rate(total_bc, total_bv))
    tree.write(xml_file, encoding="utf-8", xml_declaration=True)
    return removed, total_lc, total_lv


def main(argv=None):
    parser = argparse.ArgumentParser(description="Strip non-empty closing-delimiter-only Rust lines from Cobertura XML.")
    parser.add_argument("--repo-root", type=Path, default=Path("."))
    parser.add_argument("report", type=Path)
    args = parser.parse_args(argv)
    try:
        removed, covered, valid = strip_cobertura(args.report, args.repo_root)
    except (OSError, ValueError, ET.ParseError) as error:
        print(f"strip_cobertura_closing_delimiters: {error}", file=sys.stderr)
        return 1
    print(f"strip_cobertura_closing_delimiters: excluded {removed} closing-delimiter line(s), {covered}/{valid} lines hit")
    return 0


if __name__ == "__main__":
    sys.exit(main())
