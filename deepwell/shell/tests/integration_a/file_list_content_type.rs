/*
 * tests/integration_a/file_list_content_type.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::common;

use crate::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::models::file;
use deepwell::models::file_revision;
use deepwell::services::RequestContext;
use deepwell::services::blob::EMPTY_BLOB_HASH;
use deepwell::types::{FileRevisionType, Reference};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::{Value, json};
use std::borrow::Cow;

const SITE_SLUG: &str = "scpaiueouiuiuiui";
const PAGE_SLUG: &str = "file-list-stored-descriptor";
const FILE_NAME: &str = "800px-SCP002-new.jpg";
const FILE_MIME: &str = "image/jpeg; charset=binary";
const FILE_SIZE: i64 = 182_048;
const FILE_LABEL: &str = "JPEG image data";
const FILE_DESCRIPTION: &str = "JPEG image data, EXIF standard";

#[tokio::test]
async fn page_get_files_serializes_the_stored_content_type_descriptor() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({ "site": SITE_SLUG }))
        .expect("editable authoring site should exist")
        .site;
    let site_id = site.site_id;

    runner.set_request_context(RequestContext {
        session: None,
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        page_reference: Some(Reference::Slug(Cow::Borrowed(PAGE_SLUG))),
    });
    let page = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "stored file descriptor fixture",
            "title": "Stored file descriptor",
            "alt_title": null,
            "slug": PAGE_SLUG,
            "layout": "wikidot",
            "revision_comments": "create stored file descriptor fixture",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    );
    let page_id = page.page_id;

    let txn = runner.context().transaction();
    let file = file::ActiveModel {
        name: Set(FILE_NAME.to_owned()),
        page_id: Set(page_id),
        site_id: Set(site_id),
        ..Default::default()
    }
    .insert(txn)
    .await
    .expect("descriptor fixture file should be inserted");
    file_revision::ActiveModel {
        revision_type: Set(FileRevisionType::Create),
        revision_number: Set(0),
        file_id: Set(file.file_id),
        page_id: Set(page_id),
        site_id: Set(site_id),
        user_id: Set(ADMIN_USER_ID),
        name: Set(FILE_NAME.to_owned()),
        s3_hash: Set(EMPTY_BLOB_HASH.to_vec()),
        mime: Set(FILE_MIME.to_owned()),
        size: Set(FILE_SIZE),
        content_type_label: Set(Some(FILE_LABEL.to_owned())),
        content_type_description: Set(Some(FILE_DESCRIPTION.to_owned())),
        changes: Set(vec![
            "page".to_owned(),
            "name".to_owned(),
            "blob".to_owned(),
            "mime".to_owned(),
        ]),
        comments: Set("store the already analyzed descriptor".to_owned()),
        hidden: Set(Vec::new()),
        ..Default::default()
    }
    .insert(txn)
    .await
    .expect("descriptor fixture revision should be inserted");

    let listed = run_endpoint!(
        runner,
        page_get_files,
        json!({
            "site_id": site_id,
            "page_id": page_id,
            "deleted": false,
        }),
    );
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file_id, file.file_id);
    assert_eq!(listed[0].name, FILE_NAME);
    assert_eq!(listed[0].mime, FILE_MIME);
    assert_eq!(listed[0].size, FILE_SIZE);

    let listed_json = serde_json::to_value(&listed).expect("file list should serialize");
    let row = &listed_json[0];
    assert_eq!(
        row["content_type_label"],
        Value::String(FILE_LABEL.to_owned())
    );
    assert_eq!(
        row["content_type_description"],
        Value::String(FILE_DESCRIPTION.to_owned())
    );
    assert_eq!(row["mime"], Value::String(FILE_MIME.to_owned()));
    assert_eq!(row["size"], Value::from(FILE_SIZE));
    assert_eq!(row["file_id"], Value::from(file.file_id));
    assert!(row.get("data").is_none() || row["data"].is_null());

    let fetched = run_endpoint!(
        runner,
        file_get,
        json!({
            "site_id": site_id,
            "page_id": page_id,
            "file": file.file_id,
            "details": { "data": false },
        }),
    )
    .expect("the same file should be readable without its list descriptor");
    assert_eq!(fetched.file_id, file.file_id);
    assert_eq!(fetched.mime, FILE_MIME);
    assert_eq!(fetched.size, FILE_SIZE);
    let fetched_json = serde_json::to_value(&fetched).expect("file get should serialize");
    assert!(fetched_json.get("content_type_label").is_none());
    assert!(fetched_json.get("content_type_description").is_none());
    assert_eq!(fetched_json["mime"], Value::String(FILE_MIME.to_owned()));
    assert_eq!(fetched_json["size"], Value::from(FILE_SIZE));
}
