/*
 * tests/page_endpoints/rpc.rs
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

//! The production RPC server over a database that answers from sample rows.
//!
//! Every table starts with a sample row, built from its entity's columns, that
//! matches any query but one for the children of something. A test sets the rows it is about, calls methods over HTTP, and reads back the
//! results, the error codes and the statements that reached the database.

use super::{RPC_TOKEN, server_state};
use deepwell::api::build_server_at;
use deepwell_core::config::Config;
use deepwell_core::constants::ADMIN_USER_ID;
use deepwell_core::error::ErrorType;
use deepwell_core::models;
use deepwell_core::runtime::ServerState;
use jsonrpsee::server::ServerHandle;
use sea_orm::prelude::{EntityTrait, IpNetwork};
use sea_orm::sea_query::{ArrayType, ColumnType};
use sea_orm::{
    ColumnTrait, DatabaseConnection, DatabaseConnectionType, DbBackend, DbErr,
    ExecResult, IdenStatic, IntoMockRow, Iterable, MockDatabase, MockDatabaseConnection,
    MockDatabaseTrait, MockExecResult, QueryResult, RuntimeErr, Statement, Transaction,
    Value as SqlValue,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use time::OffsetDateTime;

pub const USER: i64 = 42;
/// A call that needs more statements loops over the same sample rows.
const MAX_STATEMENTS: usize = 2_000;
pub const SITE: i64 = 1;
pub const PAGE: i64 = 10;
pub const REVISION: i64 = 20;

type Row = BTreeMap<String, SqlValue>;
type Columns = Vec<(String, ColumnType, bool)>;

macro_rules! entities {
    ($($module:ident)*) => {
        fn entity_columns() -> HashMap<String, Columns> {
            HashMap::from([$(columns::<models::$module::Entity>()),*])
        }
    };
}

entities! {
    alias audit_log audit_monitor authorization_token blob_blacklist blob_pending
    category_policy checkuser_grant checkuser_log collaborative_entry
    collaborative_page_config component_deprecation content_rule email_token file
    file_revision filter forum_category forum_category_lock forum_critique_entry
    forum_critique_workflow forum_greenlight forum_group forum_group_lock forum_post
    forum_post_lock forum_post_revision forum_post_tag forum_reply_notification
    forum_thread forum_thread_backlink forum_thread_lock forum_thread_tag
    gdpr_request known_user login_history mass_rollback_batch mass_rollback_item
    message message_draft message_recipient message_record message_warrant
    message_warrant_log mirror_scope moderation_review_incidence
    moderation_review_item notification oauth2_authorization_code oauth2_client
    oauth2_token page page_category page_connection page_connection_missing
    page_content_gate page_deletion_approval page_draft page_edit_denied_attempt
    page_edit_lock page_file_missing page_hold page_link page_lock page_lock_release
    page_lock_whitelist page_meta_tag page_move_history page_parent page_part
    page_pull_request page_revision page_series page_series_entry
    page_translation_link page_vote platform_setting pseudonym_reveal_log
    registration_challenge registration_passcode relation role role_permission
    saml_authn_request saml_identity_provider saml_user_link session site site_alias
    site_ban_mirror site_ban_sync site_content_gate site_creation_invite site_domain
    site_family site_family_member site_icon site_ip_ban site_slot_range
    site_staff_sync site_tag site_tag_relation site_tag_role_lock site_tag_rule
    site_username_rule slug_quarantine slug_rule text text_block theme_page user
    user_content_warning_tag user_lifetime_stats user_merge user_pseudonym
    user_read_history user_read_later user_role user_site_content_gate_preference
    user_username_history vandalism_action vandalism_score
    vandalism_user_restriction wikidot_bridge_cursor wikidot_bridge_event
    wikidot_claim_token wikidot_user wikidot_user_bridge wikidot_username_capture
}

fn columns<E: EntityTrait>() -> (String, Columns) {
    let columns = E::Column::iter()
        .map(|column| {
            let definition = column.def();
            (
                column.as_str().to_owned(),
                definition.get_column_type().clone(),
                definition.is_null(),
            )
        })
        .collect();
    (E::default().table_name().to_owned(), columns)
}

/// The values that columns take when their type alone does not make a valid row.
fn sample(table: &str, column: &str) -> Option<Value> {
    Some(match (table, column) {
        ("alias", "alias_type") => json!("site"),
        ("content_rule", "kind") => json!("required_substring"),
        ("filter", "match_kind") => json!("regex"),
        ("filter", "severity") => json!("block"),
        ("login_history", "outcome") => json!("succeeded"),
        ("page", "visibility_policy") => json!("default"),
        ("page_connection" | "page_connection_missing", "connection_type") => {
            json!("link")
        }
        ("page_edit_lock", "mode") => json!("page"),
        ("page_lock", "lock_type") => json!("wikidot"),
        ("page_pull_request", "status") => json!("open"),
        ("file_revision" | "message_recipient" | "page_revision" | "user", kind)
            if kind.ends_with("_type") =>
        {
            json!("regular")
        }
        ("relation", "relation_type") => json!("member"),
        ("relation", "dest_type") => json!("site"),
        ("relation", "from_type") => json!("user"),
        ("role_permission", "resource_type") => json!("page"),
        ("role_permission", "action") => json!("view"),
        ("site", "access_policy") => json!("open"),
        ("site", "license") => json!("cc-by-sa-4.0"),
        ("site_family_member", "role") => json!("main"),
        ("slug_quarantine", "entity_type") => json!("site"),
        ("slug_quarantine", "status") => json!("pending"),
        ("slug_rule", "kind") => json!("blacklist"),
        ("text_block", "block_type") => json!("code"),
        ("user", "color_scheme") => json!("system"),
        ("user", "font_preference") => json!("default"),
        ("user", "notification_display_mode") => json!("standard"),
        ("user", "email") => json!("sample@example.com"),
        ("user", "email_verified_at") => json!(0),
        ("user", "locales") => json!(["en"]),
        ("site", "locale") => json!("en"),
        ("user_content_warning_tag", "mode") => json!("warn"),
        ("session", "expires_at") => json!(4_102_444_800_i64),
        (_, "user_id") => json!(USER),
        (_, "site_id") => json!(SITE),
        (_, "page_id") => json!(PAGE),
        (_, "slug") => json!("sample"),
        (_, "s3_hash") => json!("0123456789abcdef".repeat(4)),
        ("page", "latest_revision_id") | (_, "revision_id") => json!(REVISION),
        ("site_tag_relation", "relation_type") => json!("requires"),
        _ => return None,
    })
}

/// The value of a computed column that no table has, going by its name.
fn named_value(name: &str) -> Option<SqlValue> {
    let ends = |endings: &[&str]| endings.iter().any(|ending| name.ends_with(ending));
    if ends(&["_id", "count", "_index", "_number", "_bytes", "_total"]) {
        Some(SqlValue::BigInt(Some(1)))
    } else if ends(&["_at", "last_modified"]) {
        Some(SqlValue::TimeDateTimeWithTimeZone(Some(
            OffsetDateTime::UNIX_EPOCH,
        )))
    } else if ends(&["slug", "title", "name"]) {
        Some(SqlValue::String(Some("sample".to_owned())))
    } else if ends(&["_hash"]) {
        Some(SqlValue::Bytes(Some(b"0123456789abcdef".to_vec())))
    } else if ["cyclic", "exists", "restricted"].contains(&name)
        || ["has_", "is_"].iter().any(|start| name.starts_with(start))
    {
        Some(SqlValue::Bool(Some(false)))
    } else {
        None
    }
}

fn sql_value(kind: &ColumnType, value: Option<&Value>) -> SqlValue {
    let integer = value.and_then(Value::as_i64);
    let timestamp =
        integer.map(|seconds| OffsetDateTime::from_unix_timestamp(seconds).unwrap());
    let text = value.and_then(Value::as_str).map(str::to_owned);
    match kind {
        ColumnType::BigInteger => SqlValue::BigInt(integer),
        ColumnType::Integer => SqlValue::Int(integer.map(|value| value as i32)),
        ColumnType::SmallInteger => SqlValue::SmallInt(integer.map(|value| value as i16)),
        ColumnType::Boolean => SqlValue::Bool(value.and_then(Value::as_bool)),
        ColumnType::Double => SqlValue::Double(value.and_then(Value::as_f64)),
        ColumnType::Float => {
            SqlValue::Float(value.and_then(Value::as_f64).map(|value| value as f32))
        }
        ColumnType::Date => SqlValue::TimeDate(timestamp.map(OffsetDateTime::date)),
        ColumnType::TimestampWithTimeZone => {
            SqlValue::TimeDateTimeWithTimeZone(timestamp)
        }
        ColumnType::Binary(_) | ColumnType::VarBinary(_) | ColumnType::Blob => {
            SqlValue::Bytes(text.map(String::into_bytes))
        }
        ColumnType::Json | ColumnType::JsonBinary => {
            SqlValue::Json(value.cloned().map(Box::new))
        }
        ColumnType::Inet | ColumnType::Cidr => {
            SqlValue::IpNetwork(text.map(|address| address.parse::<IpNetwork>().unwrap()))
        }
        ColumnType::Array(element) => {
            let elements = value.and_then(Value::as_array).map(|values| {
                let values = values.iter().map(|value| sql_value(element, Some(value)));
                Box::new(values.collect())
            });
            let element = match &**element {
                ColumnType::BigInteger => ArrayType::BigInt,
                ColumnType::Integer => ArrayType::Int,
                ColumnType::SmallInteger => ArrayType::SmallInt,
                _ => ArrayType::String,
            };
            SqlValue::Array(element, elements)
        }
        _ => SqlValue::String(text),
    }
}

fn default_value(kind: &ColumnType) -> Value {
    match kind {
        ColumnType::BigInteger | ColumnType::Integer | ColumnType::SmallInteger => {
            json!(1)
        }
        ColumnType::Date | ColumnType::TimestampWithTimeZone => json!(0),
        ColumnType::Double | ColumnType::Float => json!(1.0),
        ColumnType::Binary(_) | ColumnType::VarBinary(_) | ColumnType::Blob => {
            json!("0123456789abcdef")
        }
        ColumnType::Boolean => json!(false),
        ColumnType::Json | ColumnType::JsonBinary => json!({}),
        ColumnType::Inet | ColumnType::Cidr => json!("127.0.0.1"),
        ColumnType::Array(_) => json!([]),
        _ => json!("sample"),
    }
}

/// A row for a query that selects something other than one entity.
fn untyped_row(fields: &Value) -> Row {
    let fields = fields.as_object().expect("a row is a JSON object");
    fields
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Value::Bool(value) => SqlValue::Bool(Some(*value)),
                Value::Number(value) if value.is_f64() => {
                    SqlValue::Double(value.as_f64())
                }
                Value::Number(value) => SqlValue::BigInt(value.as_i64()),
                Value::String(value) => SqlValue::String(Some(value.clone())),
                value => SqlValue::Json(Some(Box::new(value.clone()))),
            };
            (name.clone(), value)
        })
        .collect()
}

#[derive(Debug)]
pub struct World {
    columns: HashMap<String, Columns>,
    samples: HashMap<String, Row>,
    tables: HashMap<String, Vec<Row>>,
    answers: Vec<(String, Vec<Row>)>,
    pub(super) statements: Vec<String>,
    pub(super) fail_at: Option<usize>,
}

impl World {
    pub(super) fn new() -> Self {
        let columns = entity_columns();
        let mut world = Self {
            samples: HashMap::new(),
            tables: HashMap::new(),
            answers: Vec::new(),
            statements: Vec::new(),
            fail_at: None,
            columns,
        };
        for table in world.columns.keys().cloned().collect::<Vec<_>>() {
            let row = world.row(&table, &json!({}));
            world.samples.insert(table, row);
        }
        world.set("relation", [json!({"from_id": USER})]);
        for table in [
            "content_rule",
            "filter",
            "page_hold",
            "page_lock",
            "platform_setting",
            "site_ip_ban",
            "site_tag_rule",
            "user_merge",
        ] {
            world.set(table, []);
        }
        world.answer(
            "authentication_attempt",
            &json!([{"attempts": 1, "window_active": true}]),
        );
        world.answer(
            "FULL JOIN unnest",
            &json!([{"present": false, "missing": false, "external": false}]),
        );
        world.answer("AS unchanged", &json!([{"unchanged": true}]));
        world
    }

    fn row(&self, table: &str, fields: &Value) -> Row {
        let columns = &self.columns[table];
        for name in fields.as_object().expect("a row is a JSON object").keys() {
            assert!(
                columns.iter().any(|(column, ..)| column == name),
                "no column {table}.{name}",
            );
        }
        columns
            .iter()
            .map(|(name, kind, nullable)| {
                let value = match fields.get(name) {
                    Some(Value::Null) => None,
                    Some(value) => Some(value.clone()),
                    None => sample(table, name)
                        .or_else(|| (!nullable).then(|| default_value(kind))),
                };
                (name.clone(), sql_value(kind, value.as_ref()))
            })
            .collect()
    }

    /// Replaces the rows of a table. Fields that a row leaves out keep their sample value.
    pub fn set(&mut self, table: &str, rows: impl IntoIterator<Item = Value>) {
        let rows = rows.into_iter();
        let rows = rows.map(|fields| self.row(table, &fields)).collect();
        self.tables.insert(table.to_owned(), rows);
    }

    /// Answers every statement that contains `fragment` with these rows, latest answer first.
    ///
    /// The rows are a list of the selected fields, or `{"table": name, "rows": list}` for
    /// rows of a table. Those keep the sample value of every field that they leave out.
    pub fn answer(&mut self, fragment: &str, rows: &Value) {
        let table = rows["table"].as_str();
        let list = if table.is_some() { &rows["rows"] } else { rows };
        let rows = list.as_array().expect("answers are a list").iter();
        let rows = rows
            .map(|fields| match table {
                Some(table) => self.row(table, fields),
                None => untyped_row(fields),
            })
            .collect();
        self.answers.insert(0, (fragment.to_owned(), rows));
    }

    /// Signs in another user.
    pub fn sign_in(&mut self, user_id: i64) {
        let row = self.row("session", &json!({"user_id": user_id}));
        self.samples.insert("session".to_owned(), row);
    }

    /// Lets the actor do these things on the site, given as resource and action, and nothing else.
    pub fn allow(&mut self, permissions: &[(&str, &str)]) {
        let rows = permissions
            .iter()
            .map(|(resource, action)| {
                self.row(
                    "role_permission",
                    &json!({"resource_type": resource, "action": action}),
                )
            })
            .collect();
        self.tables.insert("role_permission".to_owned(), rows);
    }

    /// The statements that changed something, as `insert page`, since the last look.
    pub fn take_changes(&mut self) -> Vec<String> {
        changes(&std::mem::take(&mut self.statements))
    }

    fn rows(&self, statement: &Statement) -> Vec<Row> {
        let statement = &Statement {
            sql: statement
                .sql
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            ..statement.clone()
        };
        let query = Query::parse(&statement.sql);
        let sql = query.main;
        if let Some((_, rows)) = self
            .answers
            .iter()
            .find(|(fragment, _)| statement.sql.contains(fragment.as_str()))
        {
            return rows.clone();
        }
        let written = ["INSERT INTO ", "UPDATE "]
            .iter()
            .find_map(|start| sql.starts_with(start).then(|| table_after(sql, start))?);
        let Some(table) = written.clone().or_else(|| query.source()) else {
            return vec![self.project("", &Row::new(), &query, statement)];
        };
        let mut joins = sql.split("JOIN ");
        let mut before = joins.next().unwrap_or_default();
        let unmatched = joins.any(|join| {
            let optional = before.ends_with("LEFT ") || before.ends_with("LEFT OUTER ");
            before = join;
            let joined = table_after(join, "").and_then(|name| self.tables.get(&name));
            !optional && joined.is_some_and(Vec::is_empty)
        });
        if unmatched {
            return Vec::new();
        }
        let conditions = conditions(statement, &table);
        let mut rows = match self.tables.get(&table) {
            Some(rows) => rows
                .iter()
                .filter(|row| conditions.iter().all(|condition| condition.holds(row)))
                .cloned()
                .collect(),
            None if conditions
                .iter()
                .any(|condition| condition.column.starts_with("parent_")) =>
            {
                Vec::new()
            }
            None => {
                let mut row = self.samples.get(&table).cloned();
                if let Some(row) = &mut row {
                    let wanted = conditions.iter().filter_map(Condition::example);
                    overwrite(row, wanted.collect());
                }
                row.into_iter().collect()
            }
        };
        if sql.starts_with("SELECT COUNT(*) AS num_items") {
            return vec![untyped_row(&json!({"num_items": rows.len()}))];
        }
        if written.is_some() {
            if rows.is_empty() && sql.starts_with("INSERT") {
                rows.extend(self.samples.get(&table).cloned());
            }
            for row in &mut rows {
                overwrite(row, written_values(statement));
            }
        }
        rows.iter()
            .map(|row| self.project(&table, row, &query, statement))
            .collect()
    }

    /// Adds what a query selects to a row, by position and by name.
    fn project(
        &self,
        table: &str,
        row: &Row,
        query: &Query<'_>,
        statement: &Statement,
    ) -> Row {
        let mut projected = row.clone();
        for (index, column) in query.selected().iter().enumerate() {
            let value = literal(column.expression)
                .or_else(|| {
                    let bound = column.expression.find('$')?;
                    bound_value(statement, &column.expression[bound..])
                })
                .or_else(|| {
                    let read = column.sources.iter().filter_map(|(source, name)| {
                        if source.is_empty() || source == table {
                            return row.get(name);
                        }
                        let set = self.tables.get(source).and_then(|rows| rows.first());
                        set.or_else(|| self.samples.get(source))?.get(name)
                    });
                    let known = |value: &&SqlValue| **value != value.as_null();
                    read.clone().find(known).or(read.clone().next()).cloned()
                })
                .or_else(|| named_value(&column.alias));
            if let Some(value) = value {
                projected.insert(format!("\0{index:02}"), value.clone());
                projected.insert(column.alias.clone(), value);
            }
        }
        projected
    }

    fn record(&mut self, statement: &Statement) -> Result<(), DbErr> {
        let index = self.statements.len();
        self.statements.push(statement.sql.clone());
        if self.fail_at == Some(index) {
            return Err(DbErr::Query(RuntimeErr::Internal("lost".to_owned())));
        }
        if index > MAX_STATEMENTS {
            let endless = "the call never stops asking".to_owned();
            return Err(DbErr::Query(RuntimeErr::Internal(endless)));
        }
        Ok(())
    }
}

/// The name that follows the first `start`, without quotes.
fn word_after<'a>(sql: &'a str, start: &str) -> Option<&'a str> {
    let rest = &sql[sql.find(start)? + start.len()..];
    rest.trim_start_matches(['"', '(', ' '])
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .filter(|name| !name.is_empty())
}

/// The table that the first `start` of a statement names.
fn table_after(sql: &str, start: &str) -> Option<String> {
    word_after(sql, start).map(str::to_owned)
}

/// The number, truth value or count that an expression spells out.
fn literal(expression: &str) -> Option<SqlValue> {
    if expression.starts_with("COUNT(") {
        return Some(SqlValue::BigInt(Some(1)));
    }
    let (value, kind) = expression.split_once("::").unwrap_or((expression, ""));
    match value {
        "TRUE" => Some(SqlValue::Bool(Some(true))),
        "FALSE" => Some(SqlValue::Bool(Some(false))),
        _ if kind == "INTEGER" => Some(SqlValue::Int(Some(value.parse().ok()?))),
        _ => Some(SqlValue::BigInt(Some(value.parse().ok()?))),
    }
}

#[derive(Debug)]
struct Selected<'a> {
    expression: &'a str,
    /// The tables and columns that the expression names, in order.
    sources: Vec<(String, String)>,
    alias: String,
}

/// What the harness reads from a statement with single spaces.
struct Query<'a> {
    /// The statement without its `WITH` queries.
    main: &'a str,
    /// The tables behind the aliases and `WITH` names.
    tables: HashMap<&'a str, &'a str>,
}

impl<'a> Query<'a> {
    fn parse(sql: &'a str) -> Self {
        let sql = sql.trim_start_matches('(');
        let mut main = sql;
        let mut tables = HashMap::new();
        if sql.starts_with("WITH ") {
            main = top_level(sql, "SELECT ").map_or(sql, |start| &sql[start..]);
            for (name, query) in sql
                .match_indices(" AS ")
                .map(|(index, _)| (&sql[..index], &sql[index + 4..]))
            {
                let query = query.trim_start_matches("MATERIALIZED ");
                if query.starts_with("( ") || query.starts_with("(SELECT") {
                    let name = name.rsplit(' ').next().unwrap_or_default();
                    if let Some(table) = word_after(query, "FROM ") {
                        tables.insert(name, table);
                    }
                }
            }
        }
        let words = main.split(' ').collect::<Vec<_>>();
        for (index, word) in words.iter().enumerate() {
            if matches!(*word, "FROM" | "JOIN")
                && let Some(table) = words.get(index + 1)
            {
                let next = words.get(index + 2).copied().unwrap_or_default();
                let alias = if next == "AS" {
                    words.get(index + 3).copied().unwrap_or_default()
                } else {
                    next
                };
                let table = table.trim_matches('"');
                let table = tables.get(table).copied().unwrap_or(table);
                tables.insert(alias.trim_matches('"'), table);
            }
        }
        Self { main, tables }
    }

    fn table(&self, name: &str) -> String {
        self.tables.get(name).unwrap_or(&name).to_string()
    }

    /// The first table that the main query reads.
    fn source(&self) -> Option<String> {
        let from = top_level(self.main, "FROM ")?;
        Some(self.table(&table_after(&self.main[from..], "FROM ")?))
    }

    /// The columns that a `SELECT` or `RETURNING` lists.
    fn selected(&self) -> Vec<Selected<'a>> {
        let list = if let Some((_, list)) = self.main.split_once(" RETURNING ") {
            list
        } else if let Some(list) = self.main.strip_prefix("SELECT ") {
            let list = list.trim_start_matches("DISTINCT ");
            top_level(list, "FROM ").map_or(list, |end| list[..end].trim_end())
        } else {
            return Vec::new();
        };
        let mut depth = 0;
        list.split(|c: char| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            c == ',' && depth == 0
        })
        .map(|item| {
            let item = item.trim();
            let named = item.rsplit_once(" AS ");
            let (expression, alias) = named
                .filter(|(_, alias)| !alias.contains(')'))
                .unwrap_or((item, ""));
            let computed = ["SELECT ", "SUM(", "COUNT(", " OR ", " IS NOT NULL"];
            let read = if computed.iter().any(|part| expression.contains(part)) {
                ""
            } else {
                expression
            };
            let mut sources = read
                .split(|c: char| !c.is_ascii_alphanumeric() && !"_.\"".contains(c))
                .filter_map(|word| word.rsplit_once('.'))
                .map(|(table, name)| {
                    let table = self.table(table.trim_matches('"'));
                    (table, name.trim_matches('"').to_owned())
                })
                .collect::<Vec<_>>();
            if sources.is_empty() {
                let name = expression.trim_matches('"').to_owned();
                sources.push((String::new(), name));
            }
            let alias = if alias.is_empty() {
                sources[0].1.clone()
            } else {
                alias.trim_matches('"').to_owned()
            };
            Selected {
                expression: read,
                sources,
                alias,
            }
        })
        .collect()
    }
}

/// Where a word stands outside parentheses.
fn top_level(sql: &str, word: &str) -> Option<usize> {
    let mut depth = 0;
    sql.char_indices().find_map(|(index, c)| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        let starts = index == 0 || sql[..index].ends_with(' ');
        (depth == 0 && starts && sql[index..].starts_with(word)).then_some(index)
    })
}

fn overwrite(row: &mut Row, values: Vec<(String, SqlValue)>) {
    for (column, value) in values {
        if let Some(field) = row.get_mut(&column) {
            *field = value;
        }
    }
}

/// What a query asks of one column.
#[derive(Debug)]
struct Condition {
    column: String,
    test: Test,
}

#[derive(Debug)]
enum Test {
    OneOf(Vec<SqlValue>),
    Null(bool),
}

impl Condition {
    fn new(statement: &Statement, table: &str, sql: &str) -> Option<Self> {
        let (column, test) = if let Some(column) = sql.strip_suffix(" IS NULL") {
            (column, Test::Null(true))
        } else if let Some(column) = sql.strip_suffix(" IS NOT NULL") {
            (column, Test::Null(false))
        } else if let Some((column, list)) = sql.split_once(" IN (") {
            let values = list.trim_end_matches(')').split(", ");
            let values = values.map(|value| bound_value(statement, value));
            (column, Test::OneOf(values.collect::<Option<_>>()?))
        } else {
            let (column, value) = sql.split_once(" = ")?;
            (column, Test::OneOf(vec![bound_value(statement, value)?]))
        };
        let (source, column) = column.trim().rsplit_once('.').unwrap_or((table, column));
        (source.trim_matches('"') == table).then(|| Self {
            column: column.trim_matches(['"', ' ']).to_owned(),
            test,
        })
    }

    fn holds(&self, row: &Row) -> bool {
        row.get(&self.column).is_none_or(|value| match &self.test {
            Test::OneOf(values) => values.contains(value),
            Test::Null(null) => (*value == value.as_null()) == *null,
        })
    }

    /// The column and a value that passes the test.
    fn example(&self) -> Option<(String, SqlValue)> {
        match &self.test {
            Test::OneOf(values) => Some((self.column.clone(), values.first()?.clone())),
            Test::Null(_) => None,
        }
    }
}

/// The conditions that every matching row must meet. Leaves out what it cannot read.
fn conditions(statement: &Statement, table: &str) -> Vec<Condition> {
    let Some((_, conditions)) = statement.sql.split_once(" WHERE ") else {
        return Vec::new();
    };
    let mut depth = 0;
    let mut terms = vec![String::new()];
    for word in conditions.split_whitespace() {
        match word {
            "AND" if depth == 0 => terms.push(String::new()),
            "OR" if depth == 0 => return Vec::new(),
            "ORDER" | "GROUP" | "LIMIT" | "FOR" | "RETURNING" if depth == 0 => break,
            _ => {
                let term = terms.last_mut().unwrap();
                term.push(' ');
                term.push_str(word);
            }
        }
        depth += word.matches('(').count() as i32 - word.matches(')').count() as i32;
    }
    terms
        .iter()
        .filter(|term| !term.contains('(') || term.contains(" IN ($"))
        .filter_map(|term| Condition::new(statement, table, term))
        .collect()
}

/// The columns that an `INSERT` or `UPDATE` binds to a parameter, with the bound value.
fn written_values(statement: &Statement) -> Vec<(String, SqlValue)> {
    let sql = statement.sql.split(" WHERE ").next().unwrap_or_default();
    if sql.starts_with("UPDATE ")
        && let Some((_, assignments)) = sql.split_once(" SET ")
    {
        return assignments
            .split(", ")
            .filter_map(|assignment| assigned(statement, assignment))
            .collect();
    }
    let (Some(columns), Some((_, bound))) =
        (sql.split(['(', ')']).nth(1), sql.split_once("VALUES ("))
    else {
        return Vec::new();
    };
    columns
        .split(", ")
        .zip(bound.split(", "))
        .filter_map(|(column, value)| {
            let column = column.trim_matches('"').to_owned();
            Some((column, bound_value(statement, value)?))
        })
        .collect()
}

/// The column and value of `"column" = $1`.
fn assigned(statement: &Statement, sql: &str) -> Option<(String, SqlValue)> {
    let (column, value) = sql.split_once(" = ")?;
    let column = column.trim_matches(['"', ' ']).to_owned();
    Some((column, bound_value(statement, value)?))
}

fn bound_value(statement: &Statement, sql: &str) -> Option<SqlValue> {
    statement.values.as_ref()?.0.get(parameter(sql)?).cloned()
}

/// The index of the parameter that an expression consists of, casts aside.
fn parameter(sql: &str) -> Option<usize> {
    let sql = sql
        .trim_start_matches(['(', ' '])
        .trim_start_matches("CAST(");
    let digits = sql.strip_prefix('$')?;
    let digits = digits.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse::<usize>().ok()?.checked_sub(1)
}

#[derive(Debug)]
struct SampleDatabase(Arc<Mutex<World>>);

impl MockDatabaseTrait for SampleDatabase {
    fn execute(&mut self, _: usize, statement: Statement) -> Result<ExecResult, DbErr> {
        let mut world = locked(&self.0);
        world.record(&statement)?;
        let result = MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        };
        MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([result])
            .execute(0, statement)
    }

    fn query(
        &mut self,
        _: usize,
        statement: Statement,
    ) -> Result<Vec<QueryResult>, DbErr> {
        let mut world = locked(&self.0);
        world.record(&statement)?;
        let rows = world.rows(&statement).into_iter();
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([rows.map(IntoMockRow::into_mock_row)])
            .query(0, statement)
    }

    fn begin(&mut self) {}

    fn commit(&mut self) {
        locked(&self.0).statements.push("COMMIT".to_owned());
    }

    fn rollback(&mut self) {
        locked(&self.0).statements.push("ROLLBACK".to_owned());
    }

    fn drain_transaction_log(&mut self) -> Vec<Transaction> {
        Vec::new()
    }

    fn get_database_backend(&self) -> DbBackend {
        DbBackend::Postgres
    }

    fn ping(&self) -> Result<(), DbErr> {
        Ok(())
    }
}

/// An RPC error as a client sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub code: i32,
    pub message: String,
    pub trace: String,
}

/// The world, also after a failed assertion, so that the test reports that one.
fn locked(world: &Mutex<World>) -> MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Rpc {
    world: Arc<Mutex<World>>,
    pub state: ServerState,
    url: String,
    client: reqwest::Client,
    _handle: ServerHandle,
}

impl Rpc {
    pub async fn new() -> Self {
        Self::with_config(Config::integration_testing()).await
    }

    pub async fn with_config(config: Config) -> Self {
        let world = Arc::new(Mutex::new(World::new()));
        let connection = MockDatabaseConnection::new(SampleDatabase(Arc::clone(&world)));
        let database = DatabaseConnection::from(
            DatabaseConnectionType::MockDatabaseConnection(Arc::new(connection)),
        );
        let state = server_state(database, config).await;
        let server_state = Arc::clone(&state);
        let any_port = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let (address, handle) = build_server_at(server_state, any_port).await.unwrap();
        Self {
            world,
            state,
            url: format!("http://{address}"),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            _handle: handle,
        }
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        locked(&self.world)
    }

    /// Calls a method as the signed-in sample user, on the sample site and page.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, Failure> {
        let page = PAGE.to_string();
        let headers = [
            ("X-Deepwell-Session-Token", "sample"),
            ("X-Deepwell-Site-Id", "1"),
            ("X-Deepwell-Page", page.as_str()),
        ];
        self.call_with(method, params, &headers).await
    }

    /// Calls a method with nobody signed in.
    pub async fn call_anonymous(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        self.call_with(method, params, &[("X-Deepwell-Site-Id", "1")])
            .await
    }

    pub async fn call_with(
        &self,
        method: &str,
        params: Value,
        headers: &[(&str, &str)],
    ) -> Result<Value, Failure> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut request = self
            .client
            .post(&self.url)
            .bearer_auth(RPC_TOKEN)
            .json(&body);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let reply = request.send().await.unwrap().text().await.unwrap();
        let mut reply = serde_json::from_str::<Value>(&reply).expect(&reply);
        if let Some(result) = reply.get_mut("result") {
            return Ok(result.take());
        }
        let error = &reply["error"];
        Err(Failure {
            code: error["code"].as_i64().unwrap() as i32,
            message: error["message"].as_str().unwrap().to_owned(),
            trace: error["data"]["call_trace"]
                .as_str()
                .or_else(|| error["data"].as_str())
                .unwrap_or_default()
                .to_owned(),
        })
    }

    /// Asserts that a call is refused with this error and changes nothing.
    async fn refused(&self, method: &str, params: Value, expected: ErrorType) {
        self.world().statements.clear();
        let error = self.call(method, params).await.expect_err(method);
        assert_eq!(error.code, expected.code(), "{method}: {error:?}");
        assert_eq!(self.world().take_changes(), [""; 0], "{method}");
    }

    /// Asserts what a method returns and changes, and how it reports trouble.
    ///
    /// Without the permissions or the staff account that the case names, the call
    /// must be denied before it changes anything. When any one statement of the call fails, the
    /// caller must get an error and the transaction must roll back. Input that
    /// is not an object must be refused by a method that takes input.
    pub async fn check(&self, case: Case<'_>) {
        if let Err(problem) = self.run(&case).await {
            panic!("{}: {problem}", case.method);
        }
    }

    /// Asserts that a call is refused with this error and changes nothing.
    pub async fn check_refusal(&self, case: Case<'_>, expected: ErrorType) {
        self.prepare(&case);
        if case.anonymous {
            let error = self.call_anonymous(case.method, case.params).await;
            let error = error.expect_err(case.method);
            assert_eq!(error.code, expected.code(), "{}: {error:?}", case.method);
            assert_eq!(self.world().take_changes(), [""; 0], "{}", case.method);
        } else {
            self.refused(case.method, case.params, expected).await;
        }
    }

    fn prepare(&self, case: &Case<'_>) {
        let mut world = self.world();
        *world = World::new();
        for (table, rows) in case.tables {
            world.set(table, rows.as_array().unwrap().iter().cloned());
        }
        for (fragment, rows) in case.answers {
            world.answer(fragment, rows);
        }
        if !case.permissions.is_empty() {
            world.allow(case.permissions);
        }
        if case.staff {
            world.sign_in(ADMIN_USER_ID);
        }
    }

    async fn run(&self, case: &Case<'_>) -> Result<(), String> {
        let Case { method, params, .. } = case;
        self.prepare(case);
        if !case.permissions.is_empty() {
            self.world().allow(&[]);
            self.refused(method, params.clone(), ErrorType::PermissionDenied)
                .await;
            self.prepare(case);
        }
        if case.staff {
            self.world().sign_in(USER);
            self.refused(method, params.clone(), ErrorType::PermissionDenied)
                .await;
            self.prepare(case);
        }

        self.world().statements.clear();
        let result = self.call(method, params.clone()).await;
        let statements = std::mem::take(&mut self.world().statements);
        let result =
            result.map_err(|error| format!("{error:#?} after {statements:#?}"))?;
        contains(&result, &case.returns).map_err(|problem| {
            format!(
                "{problem} in {result}, which changed {:?}",
                changes(&statements)
            )
        })?;
        if changes(&statements) != case.changes {
            return Err(format!("changed {:?}", changes(&statements)));
        }

        let count = statements.iter().position(|sql| sql == "COMMIT");
        let statements = &statements[..count.ok_or("no commit")?];
        for (index, lost) in statements.iter().enumerate() {
            self.prepare(case);
            self.world().fail_at = Some(index);
            let outcome = self.call(method, params.clone()).await;
            let ended = std::mem::take(&mut self.world().statements);
            if outcome.is_ok() && !case.optional.iter().any(|sql| lost.contains(sql)) {
                return Err(format!("ignored the failure of {lost}"));
            }
            if outcome.is_err() && !ended.iter().any(|sql| sql == "ROLLBACK") {
                return Err(format!("did not roll back after {lost}"));
            }
        }

        self.prepare(case);
        let malformed = self.call(method, json!("not an object")).await;
        if malformed.is_ok() != case.ignores_input {
            return Err(format!("answered malformed input with {malformed:?}"));
        }
        Ok(())
    }
}

/// One call that must succeed.
#[derive(Debug, Default)]
pub struct Case<'a> {
    pub method: &'a str,
    pub params: Value,
    pub ignores_input: bool,
    /// Whether nobody is signed in. Only for calls that must be refused.
    pub anonymous: bool,
    /// Rows that replace a table's sample row.
    pub tables: &'a [(&'a str, Value)],
    /// Rows for the statements that contain a fragment.
    pub answers: &'a [(&'a str, Value)],
    /// Whether only platform staff may call the method.
    pub staff: bool,
    /// What the actor must be allowed to do, as resource and action.
    pub permissions: &'a [(&'a str, &'a str)],
    /// The result. Objects may leave out fields.
    pub returns: Value,
    /// The writes that reach the database, in order.
    pub changes: &'a [&'a str],
    /// Statements whose failure does not fail the call.
    pub optional: &'a [&'a str],
}

/// Checks that `actual` has everything in `expected`. Objects may hold more fields.
fn contains(actual: &Value, expected: &Value) -> Result<(), String> {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            expected.iter().try_for_each(|(name, expected)| {
                contains(actual.get(name).unwrap_or(&Value::Null), expected)
                    .map_err(|problem| format!("{name}: {problem}"))
            })
        }
        (Value::Array(actual), Value::Array(expected))
            if actual.len() == expected.len() =>
        {
            actual
                .iter()
                .zip(expected)
                .try_for_each(|(actual, expected)| contains(actual, expected))
        }
        _ if actual == expected => Ok(()),
        _ => Err(format!("{actual} is not {expected}")),
    }
}

fn changes(statements: &[String]) -> Vec<String> {
    statements
        .iter()
        .filter_map(|sql| {
            let (verb, table) = [
                ("insert", "INSERT INTO "),
                ("update", "UPDATE "),
                ("delete", "DELETE FROM "),
            ]
            .iter()
            .find_map(|(verb, start)| Some((verb, table_after(sql, start)?)))?;
            Some(format!("{verb} {table}"))
        })
        .collect()
}
