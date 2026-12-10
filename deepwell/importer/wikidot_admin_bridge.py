#!/usr/bin/env python3
"""Offline parser and one-time bulk importer for Wikidot _admin settings and bans."""

from __future__ import annotations

import argparse
import json
import re
from dataclasses import asdict, dataclass, field
from html.parser import HTMLParser
from pathlib import Path
from typing import Any


@dataclass
class AdminSettingsSnapshot:
    name: str | None = None
    tagline: str | None = None
    description: str | None = None
    locale: str | None = None
    default_page: str | None = None
    top_bar_page: str | None = None
    side_bar_page: str | None = None
    access_policy: str | None = None
    forum_max_nest_level: int | None = None
    enable_section_editing: bool | None = None
    enable_append_editing: bool | None = None
    enable_data_forms: bool | None = None

    def to_payload(self) -> dict[str, Any]:
        return {k: v for k, v in asdict(self).items() if v is not None}


@dataclass
class AdminBanRecord:
    username: str
    wikidot_user_id: int | None = None
    banned_until: str | None = None
    public_reason: str = ""
    private_reason: str = ""
    banned_by: str | None = None

    def to_payload(self) -> dict[str, Any]:
        return asdict(self)


@dataclass
class AdminBridgeBundle:
    site_id: int
    dry_run: bool = False
    settings: AdminSettingsSnapshot | None = None
    bans: list[AdminBanRecord] = field(default_factory=list)

    def to_payload(self) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "site_id": self.site_id,
            "dry_run": self.dry_run,
            "bans": [ban.to_payload() for ban in self.bans],
        }
        if self.settings is not None:
            payload["settings"] = self.settings.to_payload()
        return payload


class _WikidotBanTableParser(HTMLParser):
    """Extracts rows from a saved Wikidot _admin banned-users HTML table."""

    def __init__(self) -> None:
        super().__init__()
        self._in_tr = False
        self._in_td = False
        self._current_row: list[str] = []
        self._current_cell: list[str] = []
        self._current_user_id: int | None = None
        self.rows: list[tuple[list[str], int | None]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        attr_map = dict(attrs)
        if tag == "tr":
            self._in_tr = True
            self._current_row = []
            self._current_user_id = None
        elif tag == "td" and self._in_tr:
            self._in_td = True
            self._current_cell = []
        elif self._in_td and tag == "a":
            onclick = attr_map.get("onclick") or ""
            match = re.search(r"userInfo\((\d+)\)", onclick)
            if match:
                self._current_user_id = int(match.group(1))

    def handle_endtag(self, tag: str) -> None:
        if tag == "td" and self._in_td:
            self._in_td = False
            self._current_row.append("".join(self._current_cell).strip())
        elif tag == "tr" and self._in_tr:
            self._in_tr = False
            if self._current_row:
                self.rows.append((self._current_row, self._current_user_id))

    def handle_data(self, data: str) -> None:
        if self._in_td:
            self._current_cell.append(data)


def parse_wikidot_bans_html(html: str) -> list[AdminBanRecord]:
    """Parse a saved Wikidot _admin bans table HTML export into AdminBanRecord items."""
    parser = _WikidotBanTableParser()
    parser.feed(html)
    records: list[AdminBanRecord] = []
    for cells, user_id in parser.rows:
        if not cells:
            continue
        username = cells[0].strip()
        if not username:
            continue
        reason = cells[1].strip() if len(cells) > 1 else ""
        banned_until_raw = cells[2].strip() if len(cells) > 2 else ""
        banned_until = (
            banned_until_raw
            if re.fullmatch(r"\d{4}-\d{2}-\d{2}", banned_until_raw)
            else None
        )
        banned_by = cells[3].strip() if len(cells) > 3 and cells[3].strip() else None
        records.append(
            AdminBanRecord(
                username=username,
                wikidot_user_id=user_id,
                banned_until=banned_until,
                public_reason=reason,
                private_reason=reason,
                banned_by=banned_by,
            )
        )
    return records


def parse_wikidot_settings_json(data: dict[str, Any]) -> AdminSettingsSnapshot:
    """Normalize an exported Wikidot _admin general settings JSON object."""
    return AdminSettingsSnapshot(
        name=data.get("title") or data.get("name"),
        tagline=data.get("subtitle") or data.get("tagline"),
        description=data.get("description"),
        locale=data.get("language") or data.get("locale"),
        default_page=data.get("default_page") or data.get("start_page"),
        top_bar_page=data.get("top_bar_page"),
        side_bar_page=data.get("side_bar_page"),
        access_policy=data.get("access_policy"),
        forum_max_nest_level=data.get("forum_max_nest_level"),
        enable_section_editing=data.get("enable_section_editing"),
        enable_append_editing=data.get("enable_append_editing"),
        enable_data_forms=data.get("enable_data_forms"),
    )


def build_bundle_from_exports(
    site_id: int,
    settings_json_path: Path | None = None,
    bans_html_path: Path | None = None,
    dry_run: bool = False,
) -> AdminBridgeBundle:
    settings = None
    if settings_json_path is not None:
        raw = json.loads(settings_json_path.read_text(encoding="utf-8"))
        settings = parse_wikidot_settings_json(raw)
    bans: list[AdminBanRecord] = []
    if bans_html_path is not None:
        bans = parse_wikidot_bans_html(bans_html_path.read_text(encoding="utf-8"))
    return AdminBridgeBundle(
        site_id=site_id,
        dry_run=dry_run,
        settings=settings,
        bans=bans,
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Convert saved Wikidot _admin exports into a Wikijump admin bridge bundle."
    )
    parser.add_argument("--site-id", type=int, required=True)
    parser.add_argument("--settings-json", type=Path)
    parser.add_argument("--bans-html", type=Path)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args(argv)

    bundle = build_bundle_from_exports(
        site_id=args.site_id,
        settings_json_path=args.settings_json,
        bans_html_path=args.bans_html,
        dry_run=args.dry_run,
    )
    rendered = json.dumps(bundle.to_payload(), indent=2, ensure_ascii=False)
    if args.output:
        args.output.write_text(rendered + "\n", encoding="utf-8")
    else:
        print(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
