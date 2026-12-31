/*
 * services/collaborative_edit/service.rs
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

use super::ot::{TextOperation, transform_cursor, transform_ops};
use crate::error::prelude::{Error, ErrorType, Result};
use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};
use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CollabParticipant {
    pub user_id: i64,
    pub display_name: String,
    pub cursor_anchor: usize,
    pub cursor_head: usize,
    pub joined_at_epoch_ms: i64,
    pub last_active_epoch_ms: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CollabOperationRecord {
    pub revision: u64,
    pub author_user_id: i64,
    pub operation: TextOperation,
    pub timestamp_epoch_ms: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CollabSessionSnapshot {
    pub session_id: String,
    pub site_id: i64,
    pub page_id: Option<i64>,
    pub slug: String,
    pub revision: u64,
    pub document: String,
    pub participants: Vec<CollabParticipant>,
    pub history_len: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CollabJoinInput {
    pub site_id: i64,
    pub page_id: Option<i64>,
    pub slug: String,
    pub initial_document: String,
    pub user_id: i64,
    pub display_name: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CollabOperationInput {
    pub session_id: String,
    pub user_id: i64,
    pub base_revision: u64,
    pub operation: TextOperation,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CollabOperationOutput {
    pub session_id: String,
    pub revision: u64,
    pub applied_operation: TextOperation,
    pub document: String,
    pub participants: Vec<CollabParticipant>,
}

#[derive(Debug, Clone)]
struct CollabSession {
    session_id: String,
    site_id: i64,
    page_id: Option<i64>,
    slug: String,
    document: String,
    history: Vec<CollabOperationRecord>,
    participants: BTreeMap<i64, CollabParticipant>,
}

impl CollabSession {
    fn revision(&self) -> u64 {
        self.history.len() as u64
    }

    fn snapshot(&self) -> CollabSessionSnapshot {
        CollabSessionSnapshot {
            session_id: self.session_id.clone(),
            site_id: self.site_id,
            page_id: self.page_id,
            slug: self.slug.clone(),
            revision: self.revision(),
            document: self.document.clone(),
            participants: self.participants.values().cloned().collect(),
            history_len: self.history.len(),
        }
    }
}

fn now_epoch_ms() -> i64 {
    let now = OffsetDateTime::now_utc();
    now.unix_timestamp() * 1000 + i64::from(now.millisecond())
}

fn session_key(site_id: i64, slug: &str) -> String {
    format!("collab:{site_id}:{}", slug.trim().to_ascii_lowercase())
}

fn sessions_store() -> &'static RwLock<BTreeMap<String, CollabSession>> {
    static STORE: OnceLock<RwLock<BTreeMap<String, CollabSession>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(BTreeMap::new()))
}

#[derive(Debug)]
pub struct CollaborativeEditService;

impl CollaborativeEditService {
    pub fn join_or_open(input: CollabJoinInput) -> Result<CollabSessionSnapshot> {
        if input.slug.trim().is_empty() {
            return Err(Error::new(
                "collaborative edit slug must not be empty",
                ErrorType::BadRequest,
            )
            .into());
        }
        let key = session_key(input.site_id, &input.slug);
        let now = now_epoch_ms();
        let mut store = sessions_store().write().map_err(|_| {
            Error::new(
                "collaborative edit store lock poisoned",
                ErrorType::BadRequest,
            )
        })?;

        let session = store.entry(key.clone()).or_insert_with(|| CollabSession {
            session_id: key,
            site_id: input.site_id,
            page_id: input.page_id,
            slug: input.slug.clone(),
            document: input.initial_document.clone(),
            history: Vec::new(),
            participants: BTreeMap::new(),
        });

        session
            .participants
            .entry(input.user_id)
            .and_modify(|p| {
                p.display_name = input.display_name.clone();
                p.last_active_epoch_ms = now;
            })
            .or_insert_with(|| CollabParticipant {
                user_id: input.user_id,
                display_name: input.display_name,
                cursor_anchor: 0,
                cursor_head: 0,
                joined_at_epoch_ms: now,
                last_active_epoch_ms: now,
            });

        Ok(session.snapshot())
    }

    pub fn submit_operation(
        input: CollabOperationInput,
    ) -> Result<CollabOperationOutput> {
        let mut store = sessions_store().write().map_err(|_| {
            Error::new(
                "collaborative edit store lock poisoned",
                ErrorType::BadRequest,
            )
        })?;
        let session = store.get_mut(&input.session_id).ok_or_else(|| {
            Error::new(
                "collaborative edit session not found",
                ErrorType::PageNotFound,
            )
        })?;

        let current_rev = session.revision();
        if input.base_revision > current_rev {
            return Err(Error::new(
                format!(
                    "base revision {} is ahead of session revision {current_rev}",
                    input.base_revision
                ),
                ErrorType::BadRequest,
            )
            .into());
        }

        let mut transformed = input.operation.normalize();
        for record in &session.history[input.base_revision as usize..] {
            let (client_prime, _) =
                transform_ops(&transformed, &record.operation, false)?;
            transformed = client_prime;
        }

        let updated_doc = transformed.apply(&session.document)?;
        let now = now_epoch_ms();
        let new_revision = current_rev + 1;

        for (uid, participant) in &mut session.participants {
            if *uid == input.user_id {
                participant.last_active_epoch_ms = now;
            } else {
                participant.cursor_anchor =
                    transform_cursor(participant.cursor_anchor, &transformed);
                participant.cursor_head =
                    transform_cursor(participant.cursor_head, &transformed);
            }
        }

        session.document = updated_doc.clone();
        session.history.push(CollabOperationRecord {
            revision: new_revision,
            author_user_id: input.user_id,
            operation: transformed.clone(),
            timestamp_epoch_ms: now,
        });

        Ok(CollabOperationOutput {
            session_id: session.session_id.clone(),
            revision: new_revision,
            applied_operation: transformed,
            document: updated_doc,
            participants: session.participants.values().cloned().collect(),
        })
    }

    pub fn update_cursor(
        session_id: &str,
        user_id: i64,
        cursor_anchor: usize,
        cursor_head: usize,
    ) -> Result<CollabSessionSnapshot> {
        let mut store = sessions_store().write().map_err(|_| {
            Error::new(
                "collaborative edit store lock poisoned",
                ErrorType::BadRequest,
            )
        })?;
        let session = store.get_mut(session_id).ok_or_else(|| {
            Error::new(
                "collaborative edit session not found",
                ErrorType::PageNotFound,
            )
        })?;
        let doc_len = session.document.chars().count();
        let participant = session.participants.get_mut(&user_id).ok_or_else(|| {
            Error::new(
                "user is not a participant in this collaborative session",
                ErrorType::UserNotFound,
            )
        })?;
        participant.cursor_anchor = cursor_anchor.min(doc_len);
        participant.cursor_head = cursor_head.min(doc_len);
        participant.last_active_epoch_ms = now_epoch_ms();
        Ok(session.snapshot())
    }

    pub fn leave_session(
        session_id: &str,
        user_id: i64,
    ) -> Result<Option<CollabSessionSnapshot>> {
        let mut store = sessions_store().write().map_err(|_| {
            Error::new(
                "collaborative edit store lock poisoned",
                ErrorType::BadRequest,
            )
        })?;
        let Some(session) = store.get_mut(session_id) else {
            return Ok(None);
        };
        session.participants.remove(&user_id);
        if session.participants.is_empty() {
            store.remove(session_id);
            return Ok(None);
        }
        Ok(Some(session.snapshot()))
    }

    pub fn get_snapshot(session_id: &str) -> Result<CollabSessionSnapshot> {
        let store = sessions_store().read().map_err(|_| {
            Error::new(
                "collaborative edit store lock poisoned",
                ErrorType::BadRequest,
            )
        })?;
        let session = store.get(session_id).ok_or_else(|| {
            Error::new(
                "collaborative edit session not found",
                ErrorType::PageNotFound,
            )
        })?;
        Ok(session.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::thread;

    static STORE_TESTS: Mutex<()> = Mutex::new(());

    /// One test poisons the shared store, so tests that use it take turns.
    fn exclusive_store() -> MutexGuard<'static, ()> {
        STORE_TESTS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn join(slug: &str, user_id: i64, display_name: &str) -> CollabSessionSnapshot {
        CollaborativeEditService::join_or_open(CollabJoinInput {
            site_id: 9002,
            page_id: None,
            slug: slug.to_owned(),
            initial_document: "Hello".to_owned(),
            user_id,
            display_name: display_name.to_owned(),
        })
        .unwrap()
    }

    fn submission(
        session_id: &str,
        base_revision: u64,
        operation: &TextOperation,
    ) -> CollabOperationInput {
        CollabOperationInput {
            session_id: session_id.to_owned(),
            user_id: 10,
            base_revision,
            operation: operation.clone(),
        }
    }

    #[test]
    fn a_session_needs_a_slug() {
        let _exclusive = exclusive_store();
        let error = CollaborativeEditService::join_or_open(CollabJoinInput {
            site_id: 9002,
            page_id: None,
            slug: "  ".to_owned(),
            initial_document: String::new(),
            user_id: 10,
            display_name: "Alice".to_owned(),
        })
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn rejoining_updates_the_name_and_keeps_the_cursor() {
        let _exclusive = exclusive_store();
        let session_id = join("rejoin", 10, "Alice").session_id;
        CollaborativeEditService::update_cursor(&session_id, 10, 3, 99).unwrap();
        let rejoined = join(" Rejoin", 10, "Alicia");
        assert_eq!(rejoined.session_id, session_id);
        assert_eq!(rejoined.participants.len(), 1);
        let participant = &rejoined.participants[0];
        assert_eq!(participant.display_name, "Alicia");
        assert_eq!((participant.cursor_anchor, participant.cursor_head), (3, 5));
        let snapshot = CollaborativeEditService::get_snapshot(&session_id).unwrap();
        assert_eq!(snapshot, rejoined);
        let left = CollaborativeEditService::leave_session(&session_id, 10).unwrap();
        assert_eq!(left, None);
    }

    #[test]
    fn unknown_sessions_and_participants_are_refused() {
        let _exclusive = exclusive_store();
        let missing = "collab:9002:missing";
        let operation = TextOperation::new();
        let submitted = CollaborativeEditService::submit_operation(submission(
            missing, 0, &operation,
        ));
        assert_eq!(submitted.unwrap_err().error_type, ErrorType::PageNotFound);
        for snapshot in [
            CollaborativeEditService::update_cursor(missing, 10, 0, 0),
            CollaborativeEditService::get_snapshot(missing),
        ] {
            assert_eq!(snapshot.unwrap_err().error_type, ErrorType::PageNotFound);
        }
        let left = CollaborativeEditService::leave_session(missing, 10).unwrap();
        assert_eq!(left, None);

        let session_id = join("strangers", 10, "Alice").session_id;
        let moved = CollaborativeEditService::update_cursor(&session_id, 20, 0, 0);
        assert_eq!(moved.unwrap_err().error_type, ErrorType::UserNotFound);
        CollaborativeEditService::leave_session(&session_id, 10).unwrap();
    }

    #[test]
    fn a_refused_operation_leaves_the_session_usable() {
        let _exclusive = exclusive_store();
        let before = join("refused", 10, "Alice");
        let session_id = &before.session_id;
        let mut valid = TextOperation::new();
        valid.retain(5).insert("!");
        let mut overflowing = TextOperation::new();
        overflowing.delete(usize::MAX).retain(6);
        for (base_revision, operation) in [(1, &valid), (0, &overflowing)] {
            let input = submission(session_id, base_revision, operation);
            let error = CollaborativeEditService::submit_operation(input).unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
        }
        let after = CollaborativeEditService::get_snapshot(session_id).unwrap();
        assert_eq!(after, before);

        let input = submission(session_id, 0, &valid);
        let output = CollaborativeEditService::submit_operation(input).unwrap();
        assert_eq!((output.revision, output.document.as_str()), (1, "Hello!"));
        CollaborativeEditService::leave_session(session_id, 10).unwrap();
    }

    fn panic_while_writing() {
        let _store = sessions_store().write().unwrap();
        panic!("a writer fails");
    }

    #[test]
    fn a_poisoned_store_is_reported_by_every_call() {
        let _exclusive = exclusive_store();
        thread::spawn(panic_while_writing).join().unwrap_err();
        let input = CollabJoinInput {
            site_id: 9002,
            page_id: None,
            slug: "poisoned".to_owned(),
            initial_document: String::new(),
            user_id: 10,
            display_name: "Alice".to_owned(),
        };
        let submitted = submission("any", 0, &TextOperation::new());
        let failures = [
            CollaborativeEditService::join_or_open(input).err(),
            CollaborativeEditService::submit_operation(submitted).err(),
            CollaborativeEditService::update_cursor("any", 10, 0, 0).err(),
            CollaborativeEditService::leave_session("any", 10).err(),
            CollaborativeEditService::get_snapshot("any").err(),
        ];
        sessions_store().clear_poison();
        for failure in failures {
            let error = failure.unwrap();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert_eq!(error.message, "collaborative edit store lock poisoned");
        }
    }

    #[test]
    fn multi_user_concurrent_edits_transform_and_converge() {
        let _exclusive = exclusive_store();
        let slug = "collab-test-page-ot";
        let snap1 = CollaborativeEditService::join_or_open(CollabJoinInput {
            site_id: 9001,
            page_id: Some(42),
            slug: slug.into(),
            initial_document: "Hello world".into(),
            user_id: 10,
            display_name: "Alice".into(),
        })
        .expect("alice joins");

        let snap2 = CollaborativeEditService::join_or_open(CollabJoinInput {
            site_id: 9001,
            page_id: Some(42),
            slug: slug.into(),
            initial_document: "ignored".into(),
            user_id: 20,
            display_name: "Bob".into(),
        })
        .expect("bob joins");

        assert_eq!(snap1.session_id, snap2.session_id);
        assert_eq!(snap2.participants.len(), 2);

        let _ = CollaborativeEditService::update_cursor(&snap1.session_id, 20, 6, 11)
            .expect("bob cursor");

        let mut alice_op = TextOperation::new();
        alice_op.retain(6).insert("Wikijump ").retain(5);
        let out1 = CollaborativeEditService::submit_operation(CollabOperationInput {
            session_id: snap1.session_id.clone(),
            user_id: 10,
            base_revision: 0,
            operation: alice_op,
        })
        .expect("alice submits");
        assert_eq!(out1.revision, 1);
        assert_eq!(out1.document, "Hello Wikijump world");

        let mut bob_op = TextOperation::new();
        bob_op.retain(11).insert("!");
        let out2 = CollaborativeEditService::submit_operation(CollabOperationInput {
            session_id: snap1.session_id.clone(),
            user_id: 20,
            base_revision: 0,
            operation: bob_op,
        })
        .expect("bob submits stale base revision");
        assert_eq!(out2.revision, 2);
        assert_eq!(out2.document, "Hello Wikijump world!");

        let after_alice_leaves =
            CollaborativeEditService::leave_session(&snap1.session_id, 10)
                .expect("alice leaves");
        assert!(after_alice_leaves.is_some());
        let after_bob_leaves =
            CollaborativeEditService::leave_session(&snap1.session_id, 20)
                .expect("bob leaves");
        assert!(after_bob_leaves.is_none());
    }
}
