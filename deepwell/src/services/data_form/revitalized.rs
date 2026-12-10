/*
 * services/data_form/revitalized.rs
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

//! Revitalized Data Forms: inheritance, multi-select, deselectable selects,
//! conditionals, programmatic CSS variables, `[[include]]` data export,
//! structured HTML output, and non-page storage targets.

use crate::error::prelude::{Error, ErrorType, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataFormStorageTarget {
    #[default]
    PageBody,
    AttachmentMetadata,
    StandaloneRecord,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RevitalizedFieldKind {
    #[default]
    Text,
    Wiki,
    Select,
    MultiSelect,
    Checkbox,
    File,
    Color,
    Number,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FieldCondition {
    Equals { field: String, value: String },
    NotEquals { field: String, value: String },
    Contains { field: String, value: String },
    IsEmpty { field: String },
    IsNotEmpty { field: String },
    In { field: String, values: Vec<String> },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(untagged)]
pub enum RevitalizedFieldValue {
    Single(String),
    Multiple(Vec<String>),
}

impl RevitalizedFieldValue {
    pub fn as_joined(&self, separator: &str) -> String {
        match self {
            Self::Single(s) => s.clone(),
            Self::Multiple(items) => items.join(separator),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Single(s) => s.trim().is_empty(),
            Self::Multiple(items) => items.is_empty(),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct RevitalizedFieldSchema {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub kind: RevitalizedFieldKind,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub deselectable: bool,
    #[serde(default)]
    pub default_values: Vec<String>,
    #[serde(default)]
    pub css_var: Option<String>,
    #[serde(default)]
    pub visible_when: Option<FieldCondition>,
    #[serde(default)]
    pub include_export: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct RevitalizedDataFormSchema {
    pub id: String,
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub storage_target: DataFormStorageTarget,
    #[serde(default)]
    pub css_scope: Option<String>,
    #[serde(default)]
    pub html_template: Option<String>,
    #[serde(default)]
    pub fields: Vec<RevitalizedFieldSchema>,
}

pub fn resolve_inherited_schema<F>(
    schema: &RevitalizedDataFormSchema,
    lookup_parent: F,
) -> Result<RevitalizedDataFormSchema>
where
    F: Fn(&str) -> Option<RevitalizedDataFormSchema>,
{
    let mut chain = vec![schema.clone()];
    let mut visited = BTreeSet::new();
    visited.insert(schema.id.clone());

    let mut current_parent = schema.extends.clone();
    while let Some(parent_id) = current_parent {
        if !visited.insert(parent_id.clone()) {
            return Err(Error::new(
                format!("cyclic data form inheritance detected at '{parent_id}'"),
                ErrorType::BadRequest,
            )
            .into());
        }
        let parent = lookup_parent(&parent_id).ok_or_else(|| {
            Error::new(
                format!("parent data form schema '{parent_id}' not found"),
                ErrorType::PageNotFound,
            )
        })?;
        current_parent = parent.extends.clone();
        chain.push(parent);
    }

    chain.reverse();
    let mut merged = RevitalizedDataFormSchema {
        id: schema.id.clone(),
        extends: schema.extends.clone(),
        storage_target: schema.storage_target,
        css_scope: None,
        html_template: None,
        fields: Vec::new(),
    };

    let mut index_by_name: BTreeMap<String, usize> = BTreeMap::new();
    for layer in chain {
        if layer.css_scope.is_some() {
            merged.css_scope = layer.css_scope;
        }
        if layer.html_template.is_some() {
            merged.html_template = layer.html_template;
        }
        merged.storage_target = layer.storage_target;
        for field in layer.fields {
            if let Some(&idx) = index_by_name.get(&field.name) {
                merged.fields[idx] = field;
            } else {
                let idx = merged.fields.len();
                index_by_name.insert(field.name.clone(), idx);
                merged.fields.push(field);
            }
        }
    }

    Ok(merged)
}

pub fn evaluate_condition(
    condition: &FieldCondition,
    values: &BTreeMap<String, RevitalizedFieldValue>,
) -> bool {
    match condition {
        FieldCondition::Equals { field, value } => values
            .get(field)
            .is_some_and(|v| v.as_joined(",") == *value),
        FieldCondition::NotEquals { field, value } => {
            values.get(field).is_none_or(|v| v.as_joined(",") != *value)
        }
        FieldCondition::Contains { field, value } => {
            values.get(field).is_some_and(|v| match v {
                RevitalizedFieldValue::Single(s) => s.contains(value.as_str()),
                RevitalizedFieldValue::Multiple(items) => {
                    items.iter().any(|item| item == value)
                }
            })
        }
        FieldCondition::IsEmpty { field } => values
            .get(field)
            .is_none_or(RevitalizedFieldValue::is_empty),
        FieldCondition::IsNotEmpty { field } => {
            values.get(field).is_some_and(|v| !v.is_empty())
        }
        FieldCondition::In {
            field,
            values: allowed,
        } => values
            .get(field)
            .is_some_and(|v| allowed.iter().any(|item| item == &v.as_joined(","))),
    }
}

pub fn validate_revitalized_values(
    schema: &RevitalizedDataFormSchema,
    values: &BTreeMap<String, RevitalizedFieldValue>,
) -> Result<()> {
    for field in &schema.fields {
        if let Some(cond) = &field.visible_when
            && !evaluate_condition(cond, values)
        {
            continue;
        }

        let value = values.get(&field.name);
        if field.required && value.is_none_or(RevitalizedFieldValue::is_empty) {
            return Err(Error::new(
                format!("required data form field '{}' is missing", field.name),
                ErrorType::BadRequest,
            )
            .into());
        }

        let Some(val) = value else {
            continue;
        };

        match field.kind {
            RevitalizedFieldKind::Select => {
                let selected = val.as_joined(",");
                if selected.is_empty() {
                    if !field.deselectable && !field.options.is_empty() {
                        return Err(Error::new(
                            format!("select field '{}' cannot be deselected", field.name),
                            ErrorType::BadRequest,
                        )
                        .into());
                    }
                } else if !field.options.is_empty()
                    && !field.options.contains_key(&selected)
                {
                    return Err(Error::new(
                        format!(
                            "invalid option '{}' for select field '{}'",
                            selected, field.name
                        ),
                        ErrorType::BadRequest,
                    )
                    .into());
                }
            }
            RevitalizedFieldKind::MultiSelect => {
                let items = match val {
                    RevitalizedFieldValue::Multiple(items) => items.as_slice(),
                    RevitalizedFieldValue::Single(s) if s.is_empty() => &[],
                    RevitalizedFieldValue::Single(_) => {
                        return Err(Error::new(
                            format!(
                                "multiselect field '{}' expects a list of values",
                                field.name
                            ),
                            ErrorType::BadRequest,
                        )
                        .into());
                    }
                };
                for item in items {
                    if !field.options.is_empty() && !field.options.contains_key(item) {
                        return Err(Error::new(
                            format!(
                                "invalid option '{}' for multiselect field '{}'",
                                item, field.name
                            ),
                            ErrorType::BadRequest,
                        )
                        .into());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn sanitize_css_custom_property_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches("--");
    if trimmed.is_empty() {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(format!("--df-{trimmed}"))
    } else {
        None
    }
}

fn sanitize_css_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains(';')
        || trimmed.contains('{')
        || trimmed.contains('}')
        || lower.contains("</style")
        || lower.contains("javascript:")
        || lower.contains("expression(")
        || lower.contains("@import")
    {
        return None;
    }
    Some(trimmed.to_owned())
}

pub fn generate_data_form_css(
    schema: &RevitalizedDataFormSchema,
    values: &BTreeMap<String, RevitalizedFieldValue>,
) -> String {
    let mut declarations = Vec::new();
    for field in &schema.fields {
        let Some(ref css_var) = field.css_var else {
            continue;
        };
        if let Some(cond) = &field.visible_when
            && !evaluate_condition(cond, values)
        {
            continue;
        }
        let Some(val) = values.get(&field.name) else {
            continue;
        };
        let Some(prop_name) = sanitize_css_custom_property_name(css_var) else {
            continue;
        };
        let Some(safe_val) = sanitize_css_value(&val.as_joined(" ")) else {
            continue;
        };
        declarations.push(format!("  {prop_name}: {safe_val};"));
    }
    if declarations.is_empty() {
        return String::new();
    }
    let scope = schema
        .css_scope
        .as_deref()
        .filter(|s| {
            !s.is_empty()
                && !s.contains('{')
                && !s.contains('}')
                && !s.contains("</style")
        })
        .unwrap_or(":root");
    format!("{scope} {{\n{}\n}}", declarations.join("\n"))
}

pub fn export_include_variables(
    schema: &RevitalizedDataFormSchema,
    values: &BTreeMap<String, RevitalizedFieldValue>,
) -> BTreeMap<String, String> {
    let mut exported = BTreeMap::new();
    for field in &schema.fields {
        if !field.include_export {
            continue;
        }
        if let Some(cond) = &field.visible_when
            && !evaluate_condition(cond, values)
        {
            continue;
        }
        let raw = values
            .get(&field.name)
            .map(|v| v.as_joined(", "))
            .unwrap_or_default();
        let display = match values.get(&field.name) {
            Some(RevitalizedFieldValue::Single(k)) => {
                field.options.get(k).cloned().unwrap_or_else(|| k.clone())
            }
            Some(RevitalizedFieldValue::Multiple(keys)) => keys
                .iter()
                .map(|k| field.options.get(k).cloned().unwrap_or_else(|| k.clone()))
                .collect::<Vec<_>>()
                .join(", "),
            None => String::new(),
        };
        exported.insert(format!("form_data.{}", field.name), raw);
        exported.insert(format!("form_label.{}", field.name), display);
    }
    exported
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

pub fn render_structured_html(
    schema: &RevitalizedDataFormSchema,
    values: &BTreeMap<String, RevitalizedFieldValue>,
) -> String {
    if let Some(template) = &schema.html_template {
        let mut rendered = template.clone();
        for field in &schema.fields {
            let visible = field
                .visible_when
                .as_ref()
                .is_none_or(|c| evaluate_condition(c, values));
            let replacement = if visible {
                values
                    .get(&field.name)
                    .map(|v| escape_html(&v.as_joined(", ")))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            rendered = rendered.replace(&format!("{{{{{}}}}}", field.name), &replacement);
        }
        return rendered;
    }

    let mut html = format!(
        "<section class=\"wj-data-form\" data-form-id=\"{}\">\n  <dl class=\"wj-data-form-fields\">\n",
        escape_html(&schema.id)
    );
    for field in &schema.fields {
        if let Some(cond) = &field.visible_when
            && !evaluate_condition(cond, values)
        {
            continue;
        }
        let label = if field.label.is_empty() {
            &field.name
        } else {
            &field.label
        };
        html.push_str(&format!(
            "    <div class=\"wj-data-form-row\" data-field=\"{}\">\n      <dt>{}</dt>\n      <dd>",
            escape_html(&field.name),
            escape_html(label)
        ));
        match values.get(&field.name) {
            Some(RevitalizedFieldValue::Multiple(items)) => {
                html.push_str("<ul>");
                for item in items {
                    let display = field.options.get(item).unwrap_or(item);
                    html.push_str(&format!("<li>{}</li>", escape_html(display)));
                }
                html.push_str("</ul>");
            }
            Some(RevitalizedFieldValue::Single(val)) => {
                let display = field.options.get(val).unwrap_or(val);
                html.push_str(&escape_html(display));
            }
            None => {}
        }
        html.push_str("</dd>\n    </div>\n");
    }
    html.push_str("  </dl>\n</section>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_schema() -> RevitalizedDataFormSchema {
        RevitalizedDataFormSchema {
            id: "base-item".into(),
            extends: None,
            storage_target: DataFormStorageTarget::PageBody,
            css_scope: Some(".item-card".into()),
            html_template: None,
            fields: vec![
                RevitalizedFieldSchema {
                    name: "class".into(),
                    label: "Object Class".into(),
                    kind: RevitalizedFieldKind::Select,
                    options: BTreeMap::from([
                        ("safe".into(), "Safe".into()),
                        ("euclid".into(), "Euclid".into()),
                    ]),
                    deselectable: true,
                    include_export: true,
                    ..Default::default()
                },
                RevitalizedFieldSchema {
                    name: "accent".into(),
                    label: "Accent Color".into(),
                    kind: RevitalizedFieldKind::Color,
                    css_var: Some("accent-color".into()),
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn inheritance_merges_and_detects_cycles() {
        let parent = base_schema();
        let child = RevitalizedDataFormSchema {
            id: "extended-item".into(),
            extends: Some("base-item".into()),
            storage_target: DataFormStorageTarget::AttachmentMetadata,
            css_scope: None,
            html_template: None,
            fields: vec![RevitalizedFieldSchema {
                name: "tags".into(),
                label: "Attributes".into(),
                kind: RevitalizedFieldKind::MultiSelect,
                options: BTreeMap::from([
                    ("bio".into(), "Biological".into()),
                    ("cog".into(), "Cognitohazard".into()),
                ]),
                visible_when: Some(FieldCondition::NotEquals {
                    field: "class".into(),
                    value: "safe".into(),
                }),
                include_export: true,
                ..Default::default()
            }],
        };

        let merged = resolve_inherited_schema(&child, |id| {
            if id == "base-item" {
                Some(parent.clone())
            } else {
                None
            }
        })
        .expect("inheritance should resolve");
        assert_eq!(merged.fields.len(), 3);
        assert_eq!(merged.css_scope.as_deref(), Some(".item-card"));
        assert_eq!(
            merged.storage_target,
            DataFormStorageTarget::AttachmentMetadata
        );

        let cyclic = RevitalizedDataFormSchema {
            id: "cycle-a".into(),
            extends: Some("cycle-a".into()),
            ..Default::default()
        };
        assert!(resolve_inherited_schema(&cyclic, |_| Some(cyclic.clone())).is_err());
    }

    #[test]
    fn multiselect_deselect_css_include_and_html_work_together() {
        let mut schema = base_schema();
        schema.fields.push(RevitalizedFieldSchema {
            name: "hazards".into(),
            label: "Hazards".into(),
            kind: RevitalizedFieldKind::MultiSelect,
            options: BTreeMap::from([
                ("info".into(), "Infohazard".into()),
                ("memetic".into(), "Memetic".into()),
            ]),
            include_export: true,
            ..Default::default()
        });

        let values = BTreeMap::from([
            ("class".into(), RevitalizedFieldValue::Single(String::new())),
            (
                "accent".into(),
                RevitalizedFieldValue::Single("#336699".into()),
            ),
            (
                "hazards".into(),
                RevitalizedFieldValue::Multiple(vec!["info".into(), "memetic".into()]),
            ),
        ]);

        validate_revitalized_values(&schema, &values)
            .expect("deselected select & multiselect valid");

        let css = generate_data_form_css(&schema, &values);
        assert!(css.contains(".item-card"));
        assert!(css.contains("--df-accent-color: #336699;"));

        let bad_values = BTreeMap::from([(
            "accent".into(),
            RevitalizedFieldValue::Single("red; } body { display:none".into()),
        )]);
        assert!(generate_data_form_css(&schema, &bad_values).is_empty());

        let include_vars = export_include_variables(&schema, &values);
        assert_eq!(
            include_vars.get("form_label.hazards").map(String::as_str),
            Some("Infohazard, Memetic")
        );

        let html = render_structured_html(&schema, &values);
        assert!(html.contains("<li>Infohazard</li>"));
        assert!(html.contains("<li>Memetic</li>"));
    }
}
