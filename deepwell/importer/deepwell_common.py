"""
Helper module to make sending DEEPWELL requests easier.
"""

import logging
import os
from collections.abc import Callable
from contextlib import contextmanager
from datetime import date, datetime
from functools import wraps
from typing import Any, NamedTuple, TypedDict, TypeVar

import requests
from urllib3.util import connection

logger = logging.getLogger()

T = TypeVar("T")
U = TypeVar("U")

# General JSONRPC / DEEPWELL types


class DeepwellErrorData(TypedDict):
    call_trace: str
    code_trace: str
    extra: Any


class JsonrpcError(TypedDict):
    code: int
    message: str
    data: DeepwellErrorData | str | None


class DeepwellError(RuntimeError):
    def __init__(self, error_data: JsonrpcError):
        self.error_data = error_data
        super().__init__(self._message)

    @property
    def _message(self) -> str:
        extra_data = self.error_data["data"]
        if isinstance(extra_data, dict) and "call_trace" in extra_data:
            trace = extra_data["call_trace"]
            return f"Request failure (with trace):\n{trace}"

        # fallback
        return self.error_data["message"]


# Request-specific types
# NOTE: Any timestamps need to be timezone-aware


class UploadBlobData(NamedTuple):
    uploading_user_id: int
    blob: bytes
    mime_type: str


class ImportExistingUser(NamedTuple):
    name: str
    slug: str


class ImportDeletedUser(NamedTuple):
    pass


class ImportUserData(NamedTuple):
    user_id: int
    created_at: datetime
    fetched_at: datetime
    wikidot_user_type: ImportExistingUser | ImportDeletedUser
    avatar_uploaded_blob_id: str | None
    real_name: str | None
    gender: str | None
    birthday: date | None
    location: str | None
    biography: str | None
    website: str | None
    karma: int
    is_pro: bool
    upsert: bool
    delete_old_if_same_name: bool
    importing_user_id: int
    ip_address: str


class ImportMetaTagData(NamedTuple):
    name: str
    content: str


class ImportSiteData(NamedTuple):
    site_id: int
    created_at: datetime
    name: str
    slug: str
    tagline: str
    description: str
    license: str
    locale: str
    ip_address: str
    meta_tags: tuple[ImportMetaTagData, ...] = ()


class ImportSiteMemberData(NamedTuple):
    user_id: int
    joined_at: datetime
    roles: tuple[str, ...] = ()


class ImportSiteRosterData(NamedTuple):
    site_id: int
    fetched_at: datetime
    master_admin_user_id: int | None
    members: tuple[ImportSiteMemberData, ...]
    importing_user_id: int
    ip_address: str


class ImportPageData(NamedTuple):
    page_id: int
    site_id: int
    created_at: datetime
    slug: str
    locked: bool
    discussion_thread_id: int | None
    ip_address: str
    meta_tags: tuple[ImportMetaTagData, ...] = ()


class ImportPageRevisionData(NamedTuple):
    revision_id: int
    revision_type: str
    created_at: datetime
    updated_at: datetime | None
    revision_number: int
    page_id: int
    site_id: int
    user_id: int | None
    anonymous_ip: str | None
    wikitext: str
    comments: str
    title: str
    slug: str
    tags: tuple[str, ...]


class ImportPageVoteData(NamedTuple):
    user_id: int
    value: int


class ImportPageVotesData(NamedTuple):
    site_id: int
    page_id: int
    rating_system: str
    votes: tuple[ImportPageVoteData, ...]


class ImportFileData(NamedTuple):
    site_id: int
    page_id: int
    name: str
    data: bytes
    size: int
    s3_hash: str
    user_id: int
    created_at: datetime
    revision_comments: str
    ip_address: str


class ImportWikicommaPageData(NamedTuple):
    page: ImportPageData
    revisions: tuple[ImportPageRevisionData, ...]
    votes: ImportPageVotesData | None = None


# Utilities


def map_null(value: T | None, callback: Callable[[T], U]) -> U | None:
    if value is None:
        return None

    return callback(value)


@contextmanager
def remap_connection(mapper: Callable[[str, int], tuple[str, int]]):
    original_create_connection = connection.create_connection

    @wraps(original_create_connection)
    def wrap_create_connection(address, *args, **kwargs):
        host, port = address
        host, port = mapper(host, port)
        return original_create_connection((host, port), *args, **kwargs)

    try:
        connection.create_connection = wrap_create_connection
        yield
    finally:
        connection.create_connection = original_create_connection


def remap_connection_for_s3():
    def map_local_s3(host: str, port: int) -> tuple[str, int]:
        # for local S3
        if host == "files":
            host = "localhost"

        return host, port

    return remap_connection(map_local_s3)


# Main service class


class Deepwell:
    def __init__(self, host: str, port: int, token: str | None = None) -> None:
        self.host = host
        self.port = port
        self.endpoint = f"http://{host}:{port}/jsonrpc"
        self.session = requests.Session()
        resolved_token = (
            token if token is not None else os.environ.get("DEEPWELL_RPC_TOKEN")
        )
        if resolved_token:
            self.session.headers["Authorization"] = f"Bearer {resolved_token}"

    def request(self, method: str, data: Any, id: int = 0) -> Any:
        logger.debug("Sent request %s (ID %d), data %r", method, id, data)
        r = self.session.post(
            self.endpoint,
            json={
                "jsonrpc": "2.0",
                "method": method,
                "params": data,
                "id": id,
            },
        )
        r.raise_for_status()
        match r.json():
            case {"jsonrpc": "2.0", "id": id, "result": data}:
                return data
            case {"jsonrpc": "2.0", "id": id, "error": data}:
                raise DeepwellError(data)
            case data:
                raise ValueError(f"Unexpected JSONRPC response: {data}")

    def upload_blob(self, request: UploadBlobData) -> str:
        # Start the upload
        logger.info("Requesting blob upload (%d bytes)", len(request.blob))
        output = self.request(
            "blob_upload",
            {
                "user_id": request.uploading_user_id,
                "blob_size": len(request.blob),
            },
        )

        # Upload to the presign URL
        blob_id = output["pending_blob_id"]
        presign_url = output["presign_url"]

        # Modify hostname to point to local S3 (same as --connect-to in curl)
        with remap_connection_for_s3():
            logger.info("Uploading blob ID %s", blob_id)
            logger.debug("Presign URL: %s", presign_url)
            r = self.session.put(
                presign_url,
                data=request.blob,
                headers={"Content-Type": request.mime_type},
            )
            r.raise_for_status()
        logger.debug("Upload finished")

        # Return the blob ID to the user to finish the upload
        return blob_id

    # TODO: type the user output
    def get_user(self, id_or_slug: int | str) -> dict[str, Any] | None:
        logger.info("Fetching user %s", id_or_slug)
        return self.request("user_get", {"user": id_or_slug})

    def user_exists(self, id_or_slug: int | str) -> bool:
        return self.get_user(id_or_slug) is not None

    def import_user(self, request: ImportUserData, index: int | None = None) -> int:
        request_data = {
            "user_id": request.user_id,
            "created_at": request.created_at.isoformat(),
            "fetched_at": request.fetched_at.isoformat(),
            "avatar_uploaded_blob_id": request.avatar_uploaded_blob_id,
            "real_name": request.real_name,
            "gender": request.gender,
            "birthday": map_null(request.birthday, lambda date: date.isoformat()),
            "location": request.location,
            "biography": request.biography,
            "website": request.website,
            "karma": request.karma,
            "is_pro": request.is_pro,
            "upsert": request.upsert,
            "delete_old_if_same_name": request.delete_old_if_same_name,
            "importing_user_id": request.importing_user_id,
            "ip_address": request.ip_address,
        }

        index_suffix = "" if index is None else f" (row {index})"
        match request.wikidot_user_type:
            case ImportExistingUser(name, slug):
                logger.info(
                    "Importing user ID %d (%s, %r)%s",
                    request.user_id,
                    name,
                    slug,
                    index_suffix,
                )
                request_data.update(
                    user_type="extant",
                    name=name,
                    slug=slug,
                )
            case ImportDeletedUser():
                logger.info(
                    "Importing user ID %d (deleted)%s",
                    request.user_id,
                    index_suffix,
                )
                request_data.update(user_type="deleted")

        logger.debug("Full request data: %r", request)

        output = self.request("import_wikidot_user", request_data)

        match output:
            case {"user_id": user_id}:
                assert user_id == request.user_id, "User ID doesn't match output"
                return user_id
            case _:
                raise ValueError(
                    f"Unexpected success output from import_wikidot_user: {output}"
                )

    def import_site(self, request: ImportSiteData) -> int:
        output = self.request(
            "import_wikidot_site",
            {
                "site_id": request.site_id,
                "created_at": request.created_at.isoformat(),
                "name": request.name,
                "slug": request.slug,
                "tagline": request.tagline,
                "description": request.description,
                "license": request.license,
                "locale": request.locale,
                "ip_address": request.ip_address,
                "meta_tags": [
                    {"name": tag.name, "content": tag.content}
                    for tag in request.meta_tags
                ],
            },
        )
        match output:
            case {"site_id": site_id}:
                assert site_id == request.site_id, "Site ID doesn't match output"
                return int(site_id)
            case _:
                raise ValueError(
                    f"Unexpected output from import_wikidot_site: {output}"
                )

    def import_site_roster(self, request: ImportSiteRosterData) -> dict[str, Any]:
        output = self.request(
            "import_wikidot_site_roster",
            {
                "site_id": request.site_id,
                "fetched_at": request.fetched_at.isoformat(),
                "master_admin_user_id": request.master_admin_user_id,
                "members": [
                    {
                        "user_id": member.user_id,
                        "joined_at": member.joined_at.isoformat(),
                        "roles": list(member.roles),
                    }
                    for member in request.members
                ],
                "importing_user_id": request.importing_user_id,
                "ip_address": request.ip_address,
            },
        )
        if not isinstance(output, dict):
            raise TypeError(
                f"Unexpected output from import_wikidot_site_roster: {output}"
            )
        return output

    def import_page(self, request: ImportPageData) -> tuple[int, int]:
        output = self.request(
            "import_wikidot_page",
            {
                "page_id": request.page_id,
                "site_id": request.site_id,
                "created_at": request.created_at.isoformat(),
                "slug": request.slug,
                "locked": request.locked,
                "discussion_thread_id": request.discussion_thread_id,
                "ip_address": request.ip_address,
                "meta_tags": [
                    {"name": tag.name, "content": tag.content}
                    for tag in request.meta_tags
                ],
            },
        )
        match output:
            case {"site_id": site_id, "page_id": page_id}:
                return int(site_id), int(page_id)
            case _:
                raise ValueError(
                    f"Unexpected output from import_wikidot_page: {output}"
                )

    def import_page_revision(self, request: ImportPageRevisionData) -> dict[str, Any]:
        output = self.request(
            "import_wikidot_page_revision",
            {
                "revision_id": request.revision_id,
                "revision_type": request.revision_type,
                "created_at": request.created_at.isoformat(),
                "updated_at": map_null(request.updated_at, lambda dt: dt.isoformat()),
                "revision_number": request.revision_number,
                "page_id": request.page_id,
                "site_id": request.site_id,
                "user_id": request.user_id,
                "anonymous_ip": request.anonymous_ip,
                "wikitext": request.wikitext,
                "comments": request.comments,
                "title": request.title,
                "slug": request.slug,
                "tags": list(request.tags),
            },
        )
        if not isinstance(output, dict):
            raise TypeError(
                f"Unexpected output from import_wikidot_page_revision: {output}"
            )
        return output

    def import_wikicomma_page(self, request: ImportWikicommaPageData) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "page_id": request.page.page_id,
            "site_id": request.page.site_id,
            "created_at": request.page.created_at.isoformat(),
            "slug": request.page.slug,
            "locked": request.page.locked,
            "discussion_thread_id": request.page.discussion_thread_id,
            "ip_address": request.page.ip_address,
            "meta_tags": [
                {"name": tag.name, "content": tag.content}
                for tag in request.page.meta_tags
            ],
            "revisions": [
                {
                    "revision_id": rev.revision_id,
                    "revision_type": rev.revision_type,
                    "created_at": rev.created_at.isoformat(),
                    "updated_at": map_null(rev.updated_at, lambda dt: dt.isoformat()),
                    "revision_number": rev.revision_number,
                    "user_id": rev.user_id,
                    "anonymous_ip": rev.anonymous_ip,
                    "wikitext": rev.wikitext,
                    "comments": rev.comments,
                    "title": rev.title,
                    "slug": rev.slug,
                    "tags": list(rev.tags),
                }
                for rev in request.revisions
            ],
            "votes": None
            if request.votes is None
            else {
                "rating_system": request.votes.rating_system,
                "votes": [
                    {"user_id": vote.user_id, "value": vote.value}
                    for vote in request.votes.votes
                ],
            },
        }
        output = self.request("import_wikidot_wikicomma_page", payload)
        if not isinstance(output, dict):
            raise TypeError(
                f"Unexpected output from import_wikidot_wikicomma_page: {output}"
            )
        return output

    def import_file(self, request: ImportFileData) -> dict[str, Any]:
        output = self.request(
            "import_wikidot_file",
            {
                "site_id": request.site_id,
                "page_id": request.page_id,
                "name": request.name,
                "data": list(request.data),
                "size": request.size,
                "s3_hash": request.s3_hash,
                "user_id": request.user_id,
                "created_at": request.created_at.isoformat(),
                "revision_comments": request.revision_comments,
                "ip_address": request.ip_address,
            },
        )
        if not isinstance(output, dict):
            raise TypeError(f"Unexpected output from import_wikidot_file: {output}")
        return output

    def import_page_votes(self, request: ImportPageVotesData) -> dict[str, Any]:
        output = self.request(
            "import_wikidot_page_votes",
            {
                "site_id": request.site_id,
                "page_id": request.page_id,
                "rating_system": request.rating_system,
                "votes": [
                    {"user_id": vote.user_id, "value": vote.value}
                    for vote in request.votes
                ],
            },
        )
        if not isinstance(output, dict):
            raise TypeError(
                f"Unexpected output from import_wikidot_page_votes: {output}"
            )
        return output

    def import_page_meta_tags(
        self, site_id: int, page_id: int, meta_tags: tuple[ImportMetaTagData, ...]
    ) -> dict[str, Any]:
        output = self.request(
            "import_wikidot_page_meta_tags",
            {
                "site_id": site_id,
                "page_id": page_id,
                "meta_tags": [
                    {"name": tag.name, "content": tag.content} for tag in meta_tags
                ],
            },
        )
        if not isinstance(output, dict):
            raise TypeError(
                f"Unexpected output from import_wikidot_page_meta_tags: {output}"
            )
        return output
