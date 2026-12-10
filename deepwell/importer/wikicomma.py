"""WikiComma dump reader, site/page importer, and incremental backup synchronizer."""

from __future__ import annotations

import hashlib
import json
import logging
import os
import shutil
import tarfile
import tempfile
from collections.abc import Iterable
from dataclasses import dataclass, field
from datetime import UTC, date, datetime
from pathlib import Path
from typing import Any

from deepwell_common import (
    Deepwell,
    ImportDeletedUser,
    ImportExistingUser,
    ImportFileData,
    ImportMetaTagData,
    ImportPageData,
    ImportPageRevisionData,
    ImportPageVoteData,
    ImportPageVotesData,
    ImportSiteData,
    ImportSiteMemberData,
    ImportSiteRosterData,
    ImportUserData,
    ImportWikicommaPageData,
)

logger = logging.getLogger(__name__)

SYNC_MANIFEST_SCHEMA = "wikijump.wikicomma_sync_manifest.v1"
SYNC_MANIFEST_FILENAME = ".wikicomma-sync-manifest.json"


def parse_rfc3339(value: str | datetime) -> datetime:
    if isinstance(value, datetime):
        return value if value.tzinfo is not None else value.replace(tzinfo=UTC)
    raw = value.strip()
    if raw.endswith("Z"):
        raw = raw[:-1] + "+00:00"
    parsed = datetime.fromisoformat(raw)
    if parsed.tzinfo is None:
        return parsed.replace(tzinfo=UTC)
    return parsed


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        while chunk := stream.read(1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def canonical_json_sha256(payload: Any) -> str:
    encoded = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return sha256_bytes(encoded)


@dataclass(frozen=True)
class WikicommaFileRecord:
    page_slug: str
    page_id: int
    name: str
    source_path: Path
    size: int
    sha256: str
    user_id: int
    created_at: datetime
    revision_comments: str = ""


@dataclass(frozen=True)
class WikicommaPageBundle:
    page: ImportPageData
    revisions: tuple[ImportPageRevisionData, ...]
    votes: ImportPageVotesData | None = None
    files: tuple[WikicommaFileRecord, ...] = ()
    content_sha256: str = ""


@dataclass(frozen=True)
class WikicommaSiteDump:
    site: ImportSiteData
    users: tuple[ImportUserData, ...]
    roster: ImportSiteRosterData | None
    pages: tuple[WikicommaPageBundle, ...]


@dataclass
class SiteImportReport:
    site_id: int
    site_slug: str
    users_imported: int = 0
    roster_synced: bool = False
    pages_imported: int = 0
    pages_skipped: int = 0
    revisions_imported: int = 0
    revisions_skipped: int = 0
    files_imported: int = 0
    votes_inserted: int = 0
    dry_run: bool = False


def _parse_meta_tags(
    raw_tags: list[dict[str, Any]] | None,
) -> tuple[ImportMetaTagData, ...]:
    if not raw_tags:
        return ()
    return tuple(
        ImportMetaTagData(name=str(item["name"]), content=str(item["content"]))
        for item in raw_tags
    )


def _parse_page_dict(
    raw: dict[str, Any],
    *,
    site_id: int,
    ip_address: str,
    files_root: Path | None,
) -> WikicommaPageBundle:
    page_id = int(raw["page_id"])
    slug = str(raw["slug"])
    created_at = parse_rfc3339(raw["created_at"])
    page_data = ImportPageData(
        page_id=page_id,
        site_id=site_id,
        created_at=created_at,
        slug=slug,
        locked=bool(raw.get("locked", False)),
        discussion_thread_id=(
            None
            if raw.get("discussion_thread_id") is None
            else int(raw["discussion_thread_id"])
        ),
        ip_address=ip_address,
        meta_tags=_parse_meta_tags(raw.get("meta_tags")),
    )

    revisions_raw = sorted(
        raw.get("revisions", []),
        key=lambda item: int(item["revision_number"]),
    )
    if not revisions_raw:
        raise ValueError(f"Page '{slug}' (ID {page_id}) has no revisions")

    revisions: list[ImportPageRevisionData] = []
    for index, rev in enumerate(revisions_raw):
        rev_number = int(rev["revision_number"])
        if rev_number != index:
            raise ValueError(
                f"Page '{slug}' revisions must be contiguous from 0 "
                f"(expected {index}, got {rev_number})"
            )
        rev_type = str(rev.get("revision_type", "create" if index == 0 else "regular"))
        user_id = None if rev.get("user_id") is None else int(rev["user_id"])
        anonymous_ip = (
            None if rev.get("anonymous_ip") is None else str(rev["anonymous_ip"])
        )
        updated_raw = rev.get("updated_at")
        revisions.append(
            ImportPageRevisionData(
                revision_id=int(rev["revision_id"]),
                revision_type=rev_type,
                created_at=parse_rfc3339(rev["created_at"]),
                updated_at=None if updated_raw is None else parse_rfc3339(updated_raw),
                revision_number=rev_number,
                page_id=page_id,
                site_id=site_id,
                user_id=user_id,
                anonymous_ip=anonymous_ip,
                wikitext=str(rev.get("wikitext", "")),
                comments=str(rev.get("comments", "")),
                title=str(rev.get("title", slug)),
                slug=str(rev.get("slug", slug)),
                tags=tuple(str(tag) for tag in rev.get("tags", [])),
            )
        )

    votes_data: ImportPageVotesData | None = None
    if raw.get("votes") is not None:
        raw_votes = raw["votes"]
        votes_data = ImportPageVotesData(
            site_id=site_id,
            page_id=page_id,
            rating_system=str(raw_votes.get("rating_system", "points")),
            votes=tuple(
                ImportPageVoteData(user_id=int(v["user_id"]), value=int(v["value"]))
                for v in raw_votes.get("votes", [])
            ),
        )

    file_records: list[WikicommaFileRecord] = []
    for file_entry in raw.get("files", []):
        file_name = str(file_entry["name"])
        rel_path = file_entry.get("path")
        if files_root is None:
            raise ValueError(
                f"Page '{slug}' references file '{file_name}' without a files root"
            )
        candidate = (
            files_root / str(rel_path) if rel_path else files_root / slug / file_name
        )
        if not candidate.is_file():
            raise FileNotFoundError(
                f"Referenced dump file missing for '{slug}/{file_name}': {candidate}"
            )
        size = int(file_entry.get("size", candidate.stat().st_size))
        digest = str(file_entry.get("sha256") or sha256_file(candidate))
        file_records.append(
            WikicommaFileRecord(
                page_slug=slug,
                page_id=page_id,
                name=file_name,
                source_path=candidate,
                size=size,
                sha256=digest,
                user_id=int(file_entry.get("user_id", -2)),
                created_at=parse_rfc3339(file_entry.get("created_at", created_at)),
                revision_comments=str(file_entry.get("revision_comments", "")),
            )
        )

    return WikicommaPageBundle(
        page=page_data,
        revisions=tuple(revisions),
        votes=votes_data,
        files=tuple(file_records),
        content_sha256=canonical_json_sha256(raw),
    )


def load_pages_from_directory(
    dump_dir: Path,
    *,
    site_id: int,
    ip_address: str = "127.0.0.255",
) -> tuple[WikicommaPageBundle, ...]:
    files_root = dump_dir / "files"
    pages_dir = dump_dir / "pages"
    pages_jsonl = dump_dir / "pages.jsonl"

    raw_pages: list[dict[str, Any]] = []
    if pages_dir.is_dir():
        for page_file in sorted(pages_dir.glob("*.json")):
            with page_file.open("r", encoding="utf-8") as stream:
                raw_pages.append(json.load(stream))
    elif pages_jsonl.is_file():
        with pages_jsonl.open("r", encoding="utf-8") as stream:
            for line in stream:
                stripped = line.strip()
                if stripped:
                    raw_pages.append(json.loads(stripped))
    else:
        raise FileNotFoundError(
            f"No pages/ directory or pages.jsonl found in WikiComma dump: {dump_dir}"
        )

    bundles = [
        _parse_page_dict(
            raw,
            site_id=site_id,
            ip_address=ip_address,
            files_root=files_root if files_root.exists() else None,
        )
        for raw in raw_pages
    ]
    bundles.sort(key=lambda item: (item.page.page_id, item.page.slug))
    return tuple(bundles)


def load_site_dump(
    dump_dir: Path,
    *,
    importing_user_id: int = -2,
    ip_address: str = "127.0.0.255",
) -> WikicommaSiteDump:
    site_json_path = dump_dir / "site.json"
    if not site_json_path.is_file():
        raise FileNotFoundError(f"Missing site.json in WikiComma dump: {dump_dir}")

    with site_json_path.open("r", encoding="utf-8") as stream:
        raw_site = json.load(stream)

    site_id = int(raw_site["site_id"])
    site = ImportSiteData(
        site_id=site_id,
        created_at=parse_rfc3339(raw_site["created_at"]),
        name=str(raw_site["name"]),
        slug=str(raw_site["slug"]),
        tagline=str(raw_site.get("tagline", "")),
        description=str(raw_site.get("description", "")),
        license=str(raw_site.get("license", "cc-by-sa-3.0")),
        locale=str(raw_site.get("locale", "en")),
        ip_address=ip_address,
        meta_tags=_parse_meta_tags(raw_site.get("meta_tags")),
    )

    users: list[ImportUserData] = []
    users_path = dump_dir / "users.json"
    if users_path.is_file():
        with users_path.open("r", encoding="utf-8") as stream:
            raw_users = json.load(stream)
        for raw_user in raw_users:
            deleted = bool(raw_user.get("deleted", False))
            user_type: ImportExistingUser | ImportDeletedUser = (
                ImportDeletedUser()
                if deleted
                else ImportExistingUser(
                    name=str(raw_user["name"]),
                    slug=str(raw_user["slug"]),
                )
            )
            bday_raw = raw_user.get("birthday")
            users.append(
                ImportUserData(
                    user_id=int(raw_user["user_id"]),
                    created_at=parse_rfc3339(raw_user["created_at"]),
                    fetched_at=parse_rfc3339(
                        raw_user.get("fetched_at", raw_user["created_at"])
                    ),
                    wikidot_user_type=user_type,
                    avatar_uploaded_blob_id=raw_user.get("avatar_uploaded_blob_id"),
                    real_name=raw_user.get("real_name"),
                    gender=raw_user.get("gender"),
                    birthday=date.fromisoformat(bday_raw) if bday_raw else None,
                    location=raw_user.get("location"),
                    biography=raw_user.get("biography"),
                    website=raw_user.get("website"),
                    karma=int(raw_user.get("karma", 0)),
                    is_pro=bool(raw_user.get("is_pro", False)),
                    upsert=bool(raw_user.get("upsert", True)),
                    delete_old_if_same_name=bool(
                        raw_user.get("delete_old_if_same_name", False)
                    ),
                    importing_user_id=importing_user_id,
                    ip_address=ip_address,
                )
            )

    roster: ImportSiteRosterData | None = None
    roster_path = dump_dir / "roster.json"
    if roster_path.is_file():
        with roster_path.open("r", encoding="utf-8") as stream:
            raw_roster = json.load(stream)
        roster = ImportSiteRosterData(
            site_id=site_id,
            fetched_at=parse_rfc3339(raw_roster["fetched_at"]),
            master_admin_user_id=(
                None
                if raw_roster.get("master_admin_user_id") is None
                else int(raw_roster["master_admin_user_id"])
            ),
            members=tuple(
                ImportSiteMemberData(
                    user_id=int(m["user_id"]),
                    joined_at=parse_rfc3339(m["joined_at"]),
                    roles=tuple(str(r) for r in m.get("roles", [])),
                )
                for m in raw_roster.get("members", [])
            ),
            importing_user_id=importing_user_id,
            ip_address=ip_address,
        )

    pages = load_pages_from_directory(dump_dir, site_id=site_id, ip_address=ip_address)
    return WikicommaSiteDump(
        site=site,
        users=tuple(users),
        roster=roster,
        pages=pages,
    )


def resolve_dump_path(
    source: Path,
) -> tuple[Path, tempfile.TemporaryDirectory[str] | None]:
    if source.is_dir():
        return source, None
    if source.is_file() and tarfile.is_tarfile(source):
        tmp = tempfile.TemporaryDirectory(prefix="wikicomma-dump-")
        with tarfile.open(source, "r:*") as archive:
            archive.extractall(tmp.name, filter="data")
        extracted = Path(tmp.name)
        if (extracted / "site.json").is_file() or (extracted / "pages").is_dir():
            return extracted, tmp
        children = [child for child in extracted.iterdir() if child.is_dir()]
        if len(children) == 1:
            return children[0], tmp
        return extracted, tmp
    raise FileNotFoundError(f"Unsupported WikiComma dump path: {source}")


class WikicommaSiteImporter:
    def __init__(
        self,
        deepwell: Deepwell,
        *,
        ip_address: str = "127.0.0.255",
        use_bundled_page_rpc: bool = True,
    ) -> None:
        self.deepwell = deepwell
        self.ip_address = ip_address
        self.use_bundled_page_rpc = use_bundled_page_rpc

    def import_pages(
        self,
        pages: Iterable[WikicommaPageBundle],
        *,
        dry_run: bool = False,
        completed_slugs: set[str] | None = None,
        checkpoint_path: Path | None = None,
    ) -> SiteImportReport:
        done = set(completed_slugs) if completed_slugs is not None else set()
        report = SiteImportReport(site_id=0, site_slug="", dry_run=dry_run)

        for bundle in pages:
            report.site_id = bundle.page.site_id
            if bundle.page.slug in done:
                report.pages_skipped += 1
                continue

            if dry_run:
                report.pages_imported += 1
                report.revisions_imported += len(bundle.revisions)
                report.files_imported += len(bundle.files)
                if bundle.votes is not None:
                    report.votes_inserted += len(bundle.votes.votes)
                continue

            if self.use_bundled_page_rpc:
                output = self.deepwell.import_wikicomma_page(
                    ImportWikicommaPageData(
                        page=bundle.page,
                        revisions=bundle.revisions,
                        votes=bundle.votes,
                    )
                )
                report.pages_imported += 1
                report.revisions_imported += int(output.get("revisions_imported", 0))
                report.revisions_skipped += int(output.get("revisions_skipped", 0))
                report.votes_inserted += int(output.get("votes_inserted", 0))
            else:
                self.deepwell.import_page(bundle.page)
                for rev in bundle.revisions:
                    self.deepwell.import_page_revision(rev)
                    report.revisions_imported += 1
                if bundle.votes is not None:
                    vote_out = self.deepwell.import_page_votes(bundle.votes)
                    report.votes_inserted += int(vote_out.get("inserted", 0))
                report.pages_imported += 1

            for file_record in bundle.files:
                blob = file_record.source_path.read_bytes()
                self.deepwell.import_file(
                    ImportFileData(
                        site_id=bundle.page.site_id,
                        page_id=bundle.page.page_id,
                        name=file_record.name,
                        data=blob,
                        size=len(blob),
                        s3_hash=file_record.sha256,
                        user_id=file_record.user_id,
                        created_at=file_record.created_at,
                        revision_comments=file_record.revision_comments,
                        ip_address=self.ip_address,
                    )
                )
                report.files_imported += 1

            done.add(bundle.page.slug)
            if checkpoint_path is not None:
                _write_json_atomic(checkpoint_path, {"completed_slugs": sorted(done)})

        return report

    def import_site_dump(
        self,
        dump: WikicommaSiteDump,
        *,
        dry_run: bool = False,
        checkpoint_path: Path | None = None,
    ) -> SiteImportReport:
        completed_slugs: set[str] = set()
        if checkpoint_path is not None and checkpoint_path.is_file():
            with checkpoint_path.open("r", encoding="utf-8") as stream:
                completed_slugs = set(json.load(stream).get("completed_slugs", []))

        if not dry_run:
            self.deepwell.import_site(dump.site)
            for user in dump.users:
                self.deepwell.import_user(user)
            if dump.roster is not None:
                self.deepwell.import_site_roster(dump.roster)

        page_report = self.import_pages(
            dump.pages,
            dry_run=dry_run,
            completed_slugs=completed_slugs,
            checkpoint_path=checkpoint_path,
        )
        page_report.site_id = dump.site.site_id
        page_report.site_slug = dump.site.slug
        page_report.users_imported = len(dump.users)
        page_report.roster_synced = dump.roster is not None
        return page_report


@dataclass(frozen=True)
class SyncFileEntry:
    relative_path: str
    size: int
    sha256: str


@dataclass(frozen=True)
class BackupSyncManifest:
    schema: str
    site_slug: str
    generated_at: str
    entries: dict[str, SyncFileEntry]

    def to_dict(self) -> dict[str, Any]:
        return {
            "schema": self.schema,
            "site_slug": self.site_slug,
            "generated_at": self.generated_at,
            "entries": {
                rel: {
                    "relative_path": e.relative_path,
                    "size": e.size,
                    "sha256": e.sha256,
                }
                for rel, e in sorted(self.entries.items())
            },
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> BackupSyncManifest:
        entries = {
            rel: SyncFileEntry(
                relative_path=str(item["relative_path"]),
                size=int(item["size"]),
                sha256=str(item["sha256"]),
            )
            for rel, item in data.get("entries", {}).items()
        }
        return cls(
            schema=str(data.get("schema", SYNC_MANIFEST_SCHEMA)),
            site_slug=str(data.get("site_slug", "")),
            generated_at=str(data.get("generated_at", "")),
            entries=entries,
        )


@dataclass
class BackupSyncDiff:
    added: list[str] = field(default_factory=list)
    updated: list[str] = field(default_factory=list)
    removed: list[str] = field(default_factory=list)
    unchanged: int = 0

    @property
    def is_empty(self) -> bool:
        return not (self.added or self.updated or self.removed)


def scan_backup_directory(root: Path, site_slug: str = "") -> BackupSyncManifest:
    resolved_slug = site_slug
    site_json = root / "site.json"
    if not resolved_slug and site_json.is_file():
        with site_json.open("r", encoding="utf-8") as stream:
            resolved_slug = str(json.load(stream).get("slug", ""))

    entries: dict[str, SyncFileEntry] = {}
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(root).as_posix()
        if rel == SYNC_MANIFEST_FILENAME or path.name.startswith("."):
            continue
        entries[rel] = SyncFileEntry(
            relative_path=rel,
            size=path.stat().st_size,
            sha256=sha256_file(path),
        )

    return BackupSyncManifest(
        schema=SYNC_MANIFEST_SCHEMA,
        site_slug=resolved_slug,
        generated_at=datetime.now(UTC).isoformat(),
        entries=entries,
    )


def compute_backup_sync_diff(
    previous: BackupSyncManifest | None,
    current: BackupSyncManifest,
) -> BackupSyncDiff:
    diff = BackupSyncDiff()
    prev_entries = {} if previous is None else previous.entries

    for rel, current_entry in sorted(current.entries.items()):
        prev_entry = prev_entries.get(rel)
        if prev_entry is None:
            diff.added.append(rel)
        elif (
            prev_entry.sha256 != current_entry.sha256
            or prev_entry.size != current_entry.size
        ):
            diff.updated.append(rel)
        else:
            diff.unchanged += 1

    for rel in sorted(prev_entries.keys()):
        if rel not in current.entries:
            diff.removed.append(rel)

    return diff


def _write_json_atomic(path: Path, payload: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(payload, stream, indent=2, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(tmp_name, path)
    except Exception:
        Path(tmp_name).unlink(missing_ok=True)
        raise


def _copy_file_atomic_verified(src: Path, dst: Path, expected_sha256: str) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{dst.name}.", dir=dst.parent)
    os.close(fd)
    tmp_path = Path(tmp_name)
    try:
        shutil.copy2(src, tmp_path)
        actual = sha256_file(tmp_path)
        if actual != expected_sha256:
            raise ValueError(
                f"Checksum mismatch copying {src} -> {dst}: "
                f"expected {expected_sha256}, got {actual}"
            )
        os.replace(tmp_path, dst)
    except Exception:
        tmp_path.unlink(missing_ok=True)
        raise


def sync_wikicomma_backup(
    source_dir: Path,
    target_dir: Path,
    *,
    prune: bool = False,
    dry_run: bool = False,
) -> BackupSyncDiff:
    manifest_path = target_dir / SYNC_MANIFEST_FILENAME
    previous: BackupSyncManifest | None = None
    if manifest_path.is_file():
        with manifest_path.open("r", encoding="utf-8") as stream:
            previous = BackupSyncManifest.from_dict(json.load(stream))

    current = scan_backup_directory(source_dir)
    diff = compute_backup_sync_diff(previous, current)

    if dry_run:
        return diff

    target_dir.mkdir(parents=True, exist_ok=True)
    for rel in diff.added + diff.updated:
        entry = current.entries[rel]
        _copy_file_atomic_verified(source_dir / rel, target_dir / rel, entry.sha256)

    if prune:
        for rel in diff.removed:
            target_file = target_dir / rel
            if target_file.is_file():
                target_file.unlink()

    _write_json_atomic(manifest_path, current.to_dict())
    return diff
