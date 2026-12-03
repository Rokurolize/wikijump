#!/usr/bin/env python3
"""Generate the editor assist catalog from the FTML revision Deepwell pins."""

from __future__ import annotations

import argparse
import glob
import json
import os
import re
import subprocess
import sys
import tomllib
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "deepwell" / "Cargo.toml"
LOCKFILE = ROOT / "deepwell" / "Cargo.lock"
OUTPUT = ROOT / "framerail" / "src" / "lib" / "wikidot" / "wikitext-catalog.json"

CONF_FILES = (
    "conf/blocks.toml",
    "conf/modules.toml",
    "docs/Blocks.md",
    "docs/Modules.md",
    "src/parsing/rule/impls/block/blocks/module/mapping.rs",
)

NATIVE_MODULES = (
    {
        "key": "BrokenRedirects",
        "names": ["BrokenRedirects"],
        "body": "none",
        "htmlAttributes": False,
        "deprecated": False,
        "description": "Lists redirects whose same-site destinations do not resolve to existing pages.",
        "arguments": [],
        "argumentSource": "native",
    },
    {
        "key": "ListRevisions",
        "names": ["ListRevisions"],
        "body": "optional",
        "htmlAttributes": False,
        "deprecated": False,
        "description": "Lists visible stored page revisions using bounded revision, page, user, date, category, and tag selectors.",
        "arguments": [
            {"name": "current", "type": "boolean", "description": "yes selects only each page's latest revision; defaults to no."},
            {"name": "type", "type": "string", "description": "Revision type filter: create, regular, rollback, undo, delete, undelete, or move."},
            {"name": "change", "type": "string", "description": "Stored change filter: wikitext, title, alt_title, slug, tags, or parent."},
            {"name": "user", "type": "string", "description": "Revision actor name or slug; a dot selects the current viewer."},
            {"name": "date", "type": "string", "description": "Revision creation date selector using the ListPages date grammar."},
            {"name": "page", "type": "string", "description": "Exact revision snapshot full slug; a dot selects the rendering page."},
            {"name": "name", "type": "string", "description": "Exact revision snapshot full slug or a trailing-* prefix pattern."},
            {"name": "category", "type": "string", "description": "Revision-slug category list, with - exclusions, * for all, and dot for the current category."},
            {"name": "tags", "type": "string", "description": "ListPages tag grammar over revision-owned tags."},
            {"name": "reverse", "type": "boolean", "description": "yes reverses the default newest-first ordering."},
            {"name": "perPage", "type": "number", "description": "Rows per page, default 20, maximum 250."},
            {"name": "limit", "type": "number", "description": "Maximum total selected rows."},
            {"name": "offset", "type": "number", "description": "Rows to skip before pagination."},
            {"name": "urlAttrPrefix", "type": "string", "description": "Prefix for independent path-pagination arguments."},
            {"name": "separate", "type": "boolean", "description": "Whether each row is wrapped in its own item container; defaults to yes."},
            {"name": "wrapper", "type": "boolean", "description": "Whether the listing is wrapped in list-pages-box; defaults to yes."},
            {"name": "prependLine", "type": "string", "description": "Line inserted before the rows."},
            {"name": "appendLine", "type": "string", "description": "Line inserted after the rows."},
        ],
        "argumentSource": "native",
    },
    {
        "key": "Overrides",
        "names": ["Overrides"],
        "body": "none",
        "htmlAttributes": False,
        "deprecated": False,
        "description": "Stores revision-owned title and description presentation metadata overrides without rendering page content.",
        "arguments": [
            {"name": "title", "type": "string", "description": "Plaintext presentation title used by listing displays."},
            {"name": "description", "type": "string", "description": "Plaintext description metadata used by listings and HTML head metadata."},
        ],
        "argumentSource": "native",
    },
    {
        "key": "Description",
        "names": ["Description"],
        "body": "raw",
        "htmlAttributes": False,
        "deprecated": False,
        "description": "Stores a revision-owned plaintext description metadata override without rendering page content.",
        "arguments": [],
        "argumentSource": "native",
    },
    {
        "key": "BanSearch",
        "names": ["BanSearch"],
        "body": "none",
        "htmlAttributes": False,
        "deprecated": False,
        "description": "Checks whether one named user is a site member, guest, or banned.",
        "arguments": [
            {
                "name": "user",
                "type": "string",
                "description": "User slug used to prefill the lookup form.",
            }
        ],
        "argumentSource": "native",
    },
    {
        "key": "PreviousPages",
        "names": ["PreviousPages"],
        "body": "none",
        "htmlAttributes": False,
        "deprecated": False,
        "description": "Lists pages that previously occupied a location before they were moved away.",
        "arguments": [
            {
                "name": "page",
                "type": "string",
                "description": "Page location to inspect; defaults to the current page or missing-page location.",
            }
        ],
        "argumentSource": "native",
    },
)

SYNTAX_RULES = (
    (
        "bold",
        "**strong text**",
        "**${}**",
        "src/parsing/rule/impls/bold.rs",
        "RULE_BOLD",
        "Bold (strong) inline text.",
    ),
    (
        "italics",
        "//emphasized text//",
        "//${}//",
        "src/parsing/rule/impls/italics.rs",
        "RULE_ITALICS",
        "Italic (emphasized) inline text.",
    ),
    (
        "page-link",
        "[[[page|label]]]",
        "[[[${page}|${label}]]]",
        "src/parsing/rule/impls/link_triple.rs",
        "RULE_LINK_TRIPLE",
        "Internal page link with a label.",
    ),
    (
        "comment",
        "[!-- comment --]",
        "[!-- ${} --]",
        "src/parsing/rule/impls/comment.rs",
        "RULE_COMMENT",
        "Wikidot comment, not rendered on the page.",
    ),
)


def pinned_revision() -> str:
    manifest = MANIFEST.read_text(encoding="utf-8")
    matches = re.findall(
        r'ftml\s*=\s*\{[^}]*rev\s*=\s*"([0-9a-f]+)"[^}]*\}', manifest
    )
    if not matches or len(set(matches)) != 1:
        raise SystemExit("expected one FTML git revision in deepwell/Cargo.toml")
    short = matches[0]
    lock = LOCKFILE.read_text(encoding="utf-8")
    full = re.search(
        r'name = "ftml"\n.*?source = "git\+https://github\.com/Rokurolize/ftml\?rev='
        + re.escape(short)
        + r"#([0-9a-f]+)\"",
        lock,
        re.DOTALL,
    )
    if full:
        return full.group(1)
    return short


RETIRED_AT_PIN = {
    "docs/Blocks.md",
    "docs/Modules.md",
}


def ftml_git_databases() -> list[str]:
    return sorted(glob.glob(str(Path.home() / ".cargo/git/db/ftml-*")))


def local_ftml_checkouts() -> list[Path]:
    candidates: list[Path] = []
    for name in ("FTML_CHECKOUT", "FTML_PATH", "FTML_SOURCE"):
        value = os.environ.get(name)
        if value:
            candidates.append(Path(value).expanduser())
    candidates.append(Path.home() / "src" / "Rokurolize" / "ftml")
    seen: set[Path] = set()
    result: list[Path] = []
    for candidate in candidates:
        try:
            resolved = candidate.resolve()
        except OSError:
            continue
        if resolved in seen:
            continue
        seen.add(resolved)
        if (resolved / ".git").exists():
            result.append(resolved)
    return result


def git_show(repo: str | Path, spec: str) -> str | None:
    result = subprocess.run(
        ["git", "-C", str(repo), "show", spec],
        capture_output=True,
        check=False,
    )
    if result.returncode != 0:
        return None
    return result.stdout.decode("utf-8")


def git_exists(repo: str | Path, spec: str) -> bool:
    result = subprocess.run(
        ["git", "-C", str(repo), "cat-file", "-e", spec],
        capture_output=True,
        check=False,
    )
    return result.returncode == 0


def read_source_from_history(repo: str | Path, revision: str, path: str) -> str | None:
    last = subprocess.run(
        ["git", "-C", str(repo), "log", "-1", "--format=%H", revision, "--", path],
        capture_output=True,
        check=False,
    )
    if last.returncode != 0:
        return None
    commit = last.stdout.decode("utf-8").strip()
    if not commit:
        return None
    if git_exists(repo, f"{commit}:{path}"):
        return git_show(repo, f"{commit}:{path}")
    if git_exists(repo, f"{commit}^:{path}"):
        return git_show(repo, f"{commit}^:{path}")
    return None


def read_source(revision: str, path: str) -> str:
    databases = ftml_git_databases()
    checkouts = local_ftml_checkouts()
    repos: list[str | Path] = [*databases, *checkouts]

    for repo in repos:
        content = git_show(repo, f"{revision}:{path}")
        if content is not None:
            return content

    if path in RETIRED_AT_PIN:
        for repo in repos:
            content = read_source_from_history(repo, revision, path)
            if content is not None:
                return content
        # Retired docs at the pinned revision are a normal condition; they
        # contribute nothing when no local history carries them.
        return ""

    url = f"https://raw.githubusercontent.com/Rokurolize/ftml/{revision}/{path}"
    try:
        with urllib.request.urlopen(url, timeout=20) as response:
            return response.read().decode("utf-8")
    except Exception as error:
        raise SystemExit(f"could not read {path} at {revision}: {error}") from error


def slugify(title: str) -> str:
    return re.sub(r"[^a-z0-9\- ]", "", title.lower()).replace(" ", "-")


def section_lines(markdown: str) -> dict[str, list[str]]:
    sections: dict[str, list[str]] = {}
    current: str | None = None
    for line in markdown.splitlines():
        if line.startswith("### "):
            current = slugify(line[4:].strip())
            sections[current] = []
        elif line.startswith("## ") and not line.startswith("### "):
            current = None
        elif current is not None:
            sections[current].append(line)
    return sections


def plain_text(text: str) -> str:
    text = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", text)
    return text.replace("`", "").replace("&mdash;", "—").strip()


def description_and_arguments(lines: list[str]) -> tuple[str, dict[str, str]]:
    description: list[str] = []
    arguments: dict[str, str] = {}
    in_arguments = False
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("Arguments"):
            in_arguments = True
            continue
        if stripped.startswith("Example") or stripped.startswith("```"):
            in_arguments = False
        if in_arguments and stripped.startswith("* `"):
            raw_names, separator, raw_detail = stripped[2:].partition("&mdash;")
            if not separator:
                raw_names, separator, raw_detail = stripped[2:].partition("—")
            if not separator:
                continue
            for name in re.findall(r"`([A-Za-z][A-Za-z0-9]*)`", raw_names):
                arguments.setdefault(name.lower(), plain_text(raw_detail))
        elif not in_arguments and not description and stripped and not stripped.startswith("|"):
            description.append(plain_text(stripped))
    return " ".join(description)[:280], arguments


def block_section_map(markdown: str) -> dict[str, str]:
    result: dict[str, str] = {}
    pattern = re.compile(r"^\|\s*\[([^\]]+)\]\(#([^)]+)\)\s*\|\s*([^|]*)\|")
    for line in markdown.splitlines():
        match = pattern.match(line)
        if not match:
            continue
        anchor = match.group(2)
        result[slugify(match.group(1))] = anchor
        for name in re.findall(r"`([^`]+)`", match.group(3)):
            result[name.lower()] = anchor
    return result


def accepted_names(key: str, entry: dict) -> list[str]:
    names = [key] if not entry.get("exclude-name", False) else []
    names.extend(entry.get("aliases", []))
    seen: set[str] = set()
    result: list[str] = []
    for name in names:
        if name.lower() not in seen:
            seen.add(name.lower())
            result.append(name)
    return result


def argument_entries(raw: dict, docs: dict[str, str]) -> list[dict]:
    entries = []
    for name, value in raw.items():
        if not isinstance(value, dict):
            continue
        entry = {
            "name": name,
            "type": value.get("type", "string"),
            "description": docs.get(name.lower(), ""),
        }
        for source_key, target_key in (
            ("default", "default"),
            ("enum", "values"),
            ("min-value", "minValue"),
            ("max-value", "maxValue"),
        ):
            if source_key in value:
                entry[target_key] = value[source_key]
        entries.append(entry)
    return sorted(entries, key=lambda item: item["name"].lower())


def build_catalog(revision: str) -> dict:
    sources = {path: read_source(revision, path) for path in CONF_FILES}
    blocks_conf = tomllib.loads(sources["conf/blocks.toml"])
    modules_conf = tomllib.loads(sources["conf/modules.toml"])
    block_sections = section_lines(sources["docs/Blocks.md"])
    module_sections = section_lines(sources["docs/Modules.md"])
    block_names = block_section_map(sources["docs/Blocks.md"])

    blocks = []
    for key, raw in blocks_conf.items():
        anchor = block_names.get(key.lower())
        fallback = accepted_names(key, raw)
        anchor = anchor or block_names.get(fallback[0].lower() if fallback else "", slugify(key))
        lines = block_sections.get(anchor, [])
        description, doc_arguments = description_and_arguments(lines)
        entry = {
            "key": key,
            "names": fallback,
            "head": raw.get("head", "none"),
            "body": raw.get("body", "none"),
            "star": bool(raw.get("accepts-star", False)),
            "score": bool(raw.get("accepts-score", False)),
            "newlines": bool(raw.get("accepts-newlines", False)),
            "htmlAttributes": bool(raw.get("html-attributes", False)),
            "deprecated": bool(raw.get("deprecated", False)),
            "special": raw.get("special", ""),
            "description": description,
            "arguments": argument_entries(raw.get("arguments", {}), doc_arguments),
        }
        blocks.append(entry)

    module_docs = sources["docs/Modules.md"]
    module_docs_present = bool(module_docs.strip())
    doc_modules = re.findall(
        r"^\|\s*\[([^\]]+)\]\(#([^)]+)\)\s*\|",
        module_docs,
        re.MULTILINE,
    )
    registry_count = re.search(
        r"MODULE_RULES:\s*\[ModuleRule;\s*(\d+)\]",
        sources["src/parsing/rule/impls/block/blocks/module/mapping.rs"],
    )
    conf_names = {
        name.lower() for key, raw in modules_conf.items() for name in accepted_names(key, raw)
    }
    documented_names = [name for name, _ in doc_modules]
    if module_docs_present:
        if not registry_count or len(doc_modules) != int(registry_count.group(1)):
            raise SystemExit("module documentation and pinned MODULE_RULES disagree")
        if not conf_names.issubset({name.lower() for name in documented_names}):
            raise SystemExit("a module in conf/modules.toml is absent from docs/Modules.md")
    elif registry_count is None:
        raise SystemExit("pinned MODULE_RULES count is missing")

    modules = []
    for key, raw in modules_conf.items():
        lines = module_sections.get(slugify(key), [])
        description, doc_arguments = description_and_arguments(lines)
        modules.append(
            {
                "key": key,
                "names": accepted_names(key, raw),
                "body": raw.get("body", "none"),
                "htmlAttributes": bool(raw.get("html-attributes", False)),
                "deprecated": bool(raw.get("deprecated", False)),
                "description": description,
                "arguments": argument_entries(raw.get("arguments", {}), doc_arguments),
                "argumentSource": "conf",
            }
        )
    if module_docs_present:
        documented_conf_names = {
            name.lower() for name in documented_names if name.lower() in conf_names
        }
        for name, anchor in doc_modules:
            if name.lower() in documented_conf_names:
                continue
            lines = module_sections.get(anchor, [])
            description, doc_arguments = description_and_arguments(lines)
            arguments = [
                {"name": key, "type": "string", "description": value}
                for key, value in sorted(doc_arguments.items())
            ]
            modules.append(
                {
                    "key": name,
                    "names": [name],
                    "body": "none",
                    "htmlAttributes": False,
                    "deprecated": False,
                    "description": description,
                    "arguments": arguments,
                    "argumentSource": "docs",
                }
            )
    modules.extend(NATIVE_MODULES)

    syntax = []
    for identifier, label, insert, path, marker, description in SYNTAX_RULES:
        content = read_source(revision, path)
        if marker not in content:
            raise SystemExit(f"{path} at {revision} no longer declares {marker}")
        syntax.append(
            {
                "id": identifier,
                "label": label,
                "insert": insert,
                "description": description,
                "source": path,
            }
        )

    return {
        "schemaVersion": 1,
        "source": {
            "repository": "https://github.com/Rokurolize/ftml",
            "revision": revision,
            "files": list(CONF_FILES) + [entry[3] for entry in SYNTAX_RULES],
        },
        "blocks": sorted(blocks, key=lambda item: item["key"].lower()),
        "modules": sorted(modules, key=lambda item: item["key"].lower()),
        "syntax": syntax,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="fail when a fresh generation differs from the committed catalog",
    )
    arguments = parser.parse_args()
    revision = pinned_revision()
    generated = json.dumps(build_catalog(revision), indent=2, ensure_ascii=False, sort_keys=True) + "\n"
    if arguments.check:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != generated:
            print(f"catalog differs from a fresh generation at FTML {revision}", file=sys.stderr)
            raise SystemExit(1)
        print(f"catalog matches FTML {revision}")
        return
    OUTPUT.write_text(generated, encoding="utf-8")
    print(f"wrote {OUTPUT.relative_to(ROOT)} from FTML {revision}")


if __name__ == "__main__":
    main()
