use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use toml::Value as TomlValue;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDeclarationEntry {
    pub name: String,
    pub group: String,
    pub description: String,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub supersedes: Vec<String>,
    #[serde(default)]
    pub deprecated: bool,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDeclarationFile {
    pub groups: BTreeMap<String, Vec<TagDeclarationEntry>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CategoryTagFieldSpec {
    GroupRef { group: String },
    InlineList { tags: Vec<String> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryTagConfig {
    pub tag_fields: BTreeMap<String, CategoryTagFieldSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TagDeclarationViolation {
    UnknownTag { tag: String },
    DeprecatedTag { tag: String },
    Conflict { tag: String, conflicts_with: String },
    MissingRequirement { tag: String, requires: String },
    UnresolvedGroupReference { field: String, group: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDeclarationValidationReport {
    pub valid: bool,
    pub violations: Vec<TagDeclarationViolation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagExpansionDirection {
    IncludeSuperseded,
    IncludeSuperseding,
    Both,
}

fn normalize_tag_name(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

fn parse_string_list(
    table: &toml::map::Map<String, TomlValue>,
    key: &str,
) -> Vec<String> {
    table
        .get(key)
        .and_then(TomlValue::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(TomlValue::as_str)
                .map(normalize_tag_name)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_tag_declaration_file(source: &str) -> Result<TagDeclarationFile, String> {
    let root: toml::map::Map<String, TomlValue> = toml::from_str(source)
        .map_err(|err| format!("invalid tag declaration TOML: {err}"))?;

    let mut groups = BTreeMap::new();
    for (group_name, section) in root {
        let Some(table) = section.as_table() else {
            return Err(format!(
                "tag declaration section '{group_name}' must be a TOML table"
            ));
        };
        let mut entries = Vec::new();
        for (tag_name, value) in table {
            let normalized_name = normalize_tag_name(tag_name);
            if normalized_name.is_empty() {
                continue;
            }
            let entry = match value {
                TomlValue::String(description) => TagDeclarationEntry {
                    name: normalized_name,
                    group: group_name.clone(),
                    description: description.clone(),
                    conflicts: Vec::new(),
                    requires: Vec::new(),
                    supersedes: Vec::new(),
                    deprecated: false,
                    hidden: false,
                },
                TomlValue::Table(meta) => TagDeclarationEntry {
                    name: normalized_name,
                    group: group_name.clone(),
                    description: meta
                        .get("description")
                        .and_then(TomlValue::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    conflicts: parse_string_list(meta, "conflicts"),
                    requires: parse_string_list(meta, "requires"),
                    supersedes: parse_string_list(meta, "supersedes"),
                    deprecated: meta
                        .get("deprecated")
                        .and_then(TomlValue::as_bool)
                        .unwrap_or(false),
                    hidden: meta
                        .get("hidden")
                        .and_then(TomlValue::as_bool)
                        .unwrap_or(false),
                },
                _ => {
                    return Err(format!(
                        "tag '{tag_name}' in group '{group_name}' must be a description string or metadata table"
                    ));
                }
            };
            entries.push(entry);
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        groups.insert(group_name, entries);
    }

    Ok(TagDeclarationFile { groups })
}

pub fn parse_category_tag_config(source: &str) -> Result<CategoryTagConfig, String> {
    let root: toml::map::Map<String, TomlValue> = toml::from_str(source)
        .map_err(|err| format!("invalid category config TOML: {err}"))?;

    let mut tag_fields = BTreeMap::new();
    if let Some(fields) = root.get("fields").and_then(TomlValue::as_table) {
        for (field_name, value) in fields {
            if !field_name.ends_with("_tags") && field_name != "tags" {
                continue;
            }
            match value {
                TomlValue::String(group) => {
                    tag_fields.insert(
                        field_name.clone(),
                        CategoryTagFieldSpec::GroupRef {
                            group: group.trim().to_owned(),
                        },
                    );
                }
                TomlValue::Array(items) => {
                    let tags = items
                        .iter()
                        .filter_map(TomlValue::as_str)
                        .map(normalize_tag_name)
                        .filter(|s| !s.is_empty())
                        .collect();
                    tag_fields.insert(
                        field_name.clone(),
                        CategoryTagFieldSpec::InlineList { tags },
                    );
                }
                _ => {}
            }
        }
    }

    Ok(CategoryTagConfig { tag_fields })
}

impl TagDeclarationFile {
    pub fn index_entries(&self) -> BTreeMap<String, &TagDeclarationEntry> {
        let mut map = BTreeMap::new();
        for entries in self.groups.values() {
            for entry in entries {
                map.insert(entry.name.clone(), entry);
            }
        }
        map
    }

    pub fn validate_tags(
        &self,
        page_tags: &[String],
        category_config: Option<&CategoryTagConfig>,
        reject_unknown: bool,
    ) -> TagDeclarationValidationReport {
        let mut violations = Vec::new();
        let index = self.index_entries();
        let mut allowed_tags: Option<BTreeSet<String>> = None;

        if let Some(cfg) = category_config {
            let mut set = BTreeSet::new();
            for (field, spec) in &cfg.tag_fields {
                match spec {
                    CategoryTagFieldSpec::GroupRef { group } => {
                        if let Some(entries) = self.groups.get(group) {
                            for entry in entries {
                                set.insert(entry.name.clone());
                            }
                        } else {
                            violations.push(
                                TagDeclarationViolation::UnresolvedGroupReference {
                                    field: field.clone(),
                                    group: group.clone(),
                                },
                            );
                        }
                    }
                    CategoryTagFieldSpec::InlineList { tags } => {
                        for tag in tags {
                            set.insert(normalize_tag_name(tag));
                        }
                    }
                }
            }
            if !cfg.tag_fields.is_empty() {
                allowed_tags = Some(set);
            }
        }

        let normalized_page_tags: BTreeSet<String> = page_tags
            .iter()
            .map(|t| normalize_tag_name(t))
            .filter(|t| !t.is_empty())
            .collect();

        for tag in &normalized_page_tags {
            if let Some(allowed) = &allowed_tags {
                if !allowed.contains(tag) {
                    violations
                        .push(TagDeclarationViolation::UnknownTag { tag: tag.clone() });
                }
            } else if reject_unknown && !index.contains_key(tag) {
                violations.push(TagDeclarationViolation::UnknownTag { tag: tag.clone() });
            }

            if let Some(entry) = index.get(tag) {
                if entry.deprecated {
                    violations.push(TagDeclarationViolation::DeprecatedTag {
                        tag: tag.clone(),
                    });
                }
                for conflict in &entry.conflicts {
                    if normalized_page_tags.contains(conflict) {
                        violations.push(TagDeclarationViolation::Conflict {
                            tag: tag.clone(),
                            conflicts_with: conflict.clone(),
                        });
                    }
                }
                for req in &entry.requires {
                    if !normalized_page_tags.contains(req) {
                        violations.push(TagDeclarationViolation::MissingRequirement {
                            tag: tag.clone(),
                            requires: req.clone(),
                        });
                    }
                }
            }
        }

        TagDeclarationValidationReport {
            valid: violations.is_empty(),
            violations,
        }
    }

    pub fn expand_tag_query(
        &self,
        seed_tags: &[String],
        direction: TagExpansionDirection,
    ) -> Vec<String> {
        let index = self.index_entries();
        let mut superseded_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in index.values() {
            for parent in &entry.supersedes {
                superseded_by
                    .entry(parent.clone())
                    .or_default()
                    .push(entry.name.clone());
            }
        }

        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        for tag in seed_tags {
            let normalized = normalize_tag_name(tag);
            if !normalized.is_empty() && visited.insert(normalized.clone()) {
                queue.push_back(normalized);
            }
        }

        while let Some(current) = queue.pop_front() {
            if matches!(
                direction,
                TagExpansionDirection::IncludeSuperseded | TagExpansionDirection::Both
            ) && let Some(entry) = index.get(&current)
            {
                for target in &entry.supersedes {
                    if visited.insert(target.clone()) {
                        queue.push_back(target.clone());
                    }
                }
            }
            if matches!(
                direction,
                TagExpansionDirection::IncludeSuperseding | TagExpansionDirection::Both
            ) && let Some(children) = superseded_by.get(&current)
            {
                for child in children {
                    if visited.insert(child.clone()) {
                        queue.push_back(child.clone());
                    }
                }
            }
        }

        visited.into_iter().collect()
    }

    pub fn generate_documentation(&self) -> String {
        let mut out = String::new();
        for (group_name, entries) in &self.groups {
            let visible: Vec<&TagDeclarationEntry> =
                entries.iter().filter(|e| !e.hidden).collect();
            if visible.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str("++ ");
            out.push_str(group_name);
            out.push('\n');
            for entry in visible {
                out.push_str("* **");
                out.push_str(&entry.name);
                out.push_str("**");
                if !entry.description.is_empty() {
                    out.push_str(": ");
                    out.push_str(&entry.description);
                }
                let mut notes = Vec::new();
                if !entry.requires.is_empty() {
                    notes.push(format!("requires: {}", entry.requires.join(", ")));
                }
                if !entry.conflicts.is_empty() {
                    notes.push(format!("conflicts: {}", entry.conflicts.join(", ")));
                }
                if !entry.supersedes.is_empty() {
                    notes.push(format!("supersedes: {}", entry.supersedes.join(", ")));
                }
                if entry.deprecated {
                    notes.push("deprecated".to_owned());
                }
                if !notes.is_empty() {
                    out.push_str(" (");
                    out.push_str(&notes.join("; "));
                    out.push(')');
                }
                out.push('\n');
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TAGS: &str = r#"
[attributes]
cube = "Of or relating to cubes"
location = "A physical place"
building = { description = "A constructed structure", supersedes = ["location"] }
safe = { description = "Object class Safe", conflicts = ["euclid"], requires = ["scp"] }
euclid = { description = "Object class Euclid", conflicts = ["safe"] }
scp = "Mainlist SCP article"
legacy = { description = "Old tag", deprecated = true }
secret = { description = "Internal", hidden = true }
"#;

    const SAMPLE_CONFIG: &str = r#"
[fields]
content = 'long_text'
attribute_tags = 'attributes'
"#;

    #[test]
    fn parses_tag_declarations_and_category_config() {
        let decl = parse_tag_declaration_file(SAMPLE_TAGS).expect("valid declarations");
        let cfg = parse_category_tag_config(SAMPLE_CONFIG).expect("valid config");
        assert_eq!(decl.groups["attributes"].len(), 8);
        assert_eq!(
            cfg.tag_fields.get("attribute_tags"),
            Some(&CategoryTagFieldSpec::GroupRef {
                group: "attributes".to_owned()
            })
        );
    }

    #[test]
    fn validates_conflicts_requirements_deprecated_and_unknown_tags() {
        let decl = parse_tag_declaration_file(SAMPLE_TAGS).expect("valid declarations");
        let cfg = parse_category_tag_config(SAMPLE_CONFIG).expect("valid config");

        let ok = decl.validate_tags(
            &["scp".to_owned(), "safe".to_owned(), "cube".to_owned()],
            Some(&cfg),
            true,
        );
        assert!(ok.valid, "{ok:?}");

        let bad = decl.validate_tags(
            &[
                "safe".to_owned(),
                "euclid".to_owned(),
                "legacy".to_owned(),
                "bogus".to_owned(),
            ],
            Some(&cfg),
            true,
        );
        assert!(!bad.valid);
        assert!(bad.violations.contains(&TagDeclarationViolation::Conflict {
            tag: "safe".to_owned(),
            conflicts_with: "euclid".to_owned(),
        }));
        assert!(
            bad.violations
                .contains(&TagDeclarationViolation::MissingRequirement {
                    tag: "safe".to_owned(),
                    requires: "scp".to_owned(),
                })
        );
        assert!(
            bad.violations
                .contains(&TagDeclarationViolation::DeprecatedTag {
                    tag: "legacy".to_owned(),
                })
        );
        assert!(
            bad.violations
                .contains(&TagDeclarationViolation::UnknownTag {
                    tag: "bogus".to_owned(),
                })
        );
    }

    #[test]
    fn expands_supersedes_in_both_directions() {
        let decl = parse_tag_declaration_file(SAMPLE_TAGS).expect("valid declarations");
        assert_eq!(
            decl.expand_tag_query(
                &["building".to_owned()],
                TagExpansionDirection::IncludeSuperseded
            ),
            vec!["building", "location"]
        );
        assert_eq!(
            decl.expand_tag_query(
                &["location".to_owned()],
                TagExpansionDirection::IncludeSuperseding
            ),
            vec!["building", "location"]
        );
    }

    #[test]
    fn generates_tag_list_documentation_excluding_hidden() {
        let decl = parse_tag_declaration_file(SAMPLE_TAGS).expect("valid declarations");
        let docs = decl.generate_documentation();
        assert!(docs.contains("++ attributes"));
        assert!(docs.contains("* **cube**: Of or relating to cubes"));
        assert!(docs.contains("supersedes: location"));
        assert!(!docs.contains("**secret**"));
    }

    fn tags(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn unknown(tag: &str) -> TagDeclarationViolation {
        TagDeclarationViolation::UnknownTag {
            tag: tag.to_owned(),
        }
    }

    #[test]
    fn malformed_files_are_refused_with_the_offending_part() {
        let cases = [
            ("not toml", "invalid tag declaration TOML"),
            (
                "attributes = 'cube'",
                "section 'attributes' must be a TOML table",
            ),
            (
                "[attributes]\ncube = 3",
                "tag 'cube' in group 'attributes' must be",
            ),
        ];
        for (source, expected) in cases {
            let error = parse_tag_declaration_file(source).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        let error = parse_category_tag_config("not toml").unwrap_err();
        assert!(error.contains("invalid category config TOML"), "{error}");
    }

    #[test]
    fn blank_tag_names_are_not_declared() {
        let decl =
            parse_tag_declaration_file("[a]\n\"  \" = \"blank\"\nCube = \"A cube\"")
                .unwrap();
        assert_eq!(
            decl.index_entries().into_keys().collect::<Vec<_>>(),
            ["cube"]
        );
    }

    #[test]
    fn category_fields_restrict_tags_to_inline_lists_and_known_groups() {
        let decl = parse_tag_declaration_file(SAMPLE_TAGS).unwrap();
        let config = parse_category_tag_config(
            "[fields]\nattribute_tags = 'absent'\ntags = [' Cube ', '', 3]\nodd_tags = 5",
        )
        .unwrap();
        assert_eq!(
            config.tag_fields,
            BTreeMap::from([
                (
                    "attribute_tags".to_owned(),
                    CategoryTagFieldSpec::GroupRef {
                        group: "absent".to_owned(),
                    },
                ),
                (
                    "tags".to_owned(),
                    CategoryTagFieldSpec::InlineList {
                        tags: tags(&["cube"]),
                    },
                ),
            ])
        );
        let report = decl.validate_tags(&tags(&["cube", "scp"]), Some(&config), false);
        assert_eq!(
            report.violations,
            [
                TagDeclarationViolation::UnresolvedGroupReference {
                    field: "attribute_tags".to_owned(),
                    group: "absent".to_owned(),
                },
                unknown("scp"),
            ]
        );
    }

    #[test]
    fn unknown_tags_are_refused_on_request_when_no_field_restricts_them() {
        let decl = parse_tag_declaration_file(SAMPLE_TAGS).unwrap();
        let config = parse_category_tag_config("title = 'No fields'").unwrap();
        assert_eq!(config, CategoryTagConfig::default());
        let page_tags = tags(&["cube", "bogus"]);
        for config in [None, Some(&config)] {
            let strict = decl.validate_tags(&page_tags, config, true);
            assert_eq!(strict.violations, [unknown("bogus")]);
            assert!(decl.validate_tags(&page_tags, config, false).valid);
        }
    }

    #[test]
    fn tags_that_supersede_each_other_are_expanded_once() {
        let decl = parse_tag_declaration_file(
            "[a]\nold = { supersedes = ['new'] }\nnew = { supersedes = ['old'] }",
        )
        .unwrap();
        assert_eq!(
            decl.expand_tag_query(
                &tags(&["old", " OLD ", ""]),
                TagExpansionDirection::Both
            ),
            ["new", "old"]
        );
    }

    #[test]
    fn documentation_separates_groups_and_leaves_out_fully_hidden_ones() {
        let decl = parse_tag_declaration_file(
            r#"
[alpha]
a = ""
[beta]
b = { description = "Second", requires = ["a"], conflicts = ["c"], deprecated = true }
[staff]
s = { description = "Internal", hidden = true }
"#,
        )
        .unwrap();
        assert_eq!(
            decl.generate_documentation(),
            "++ alpha\n* **a**\n\n++ beta\n* **b**: Second (requires: a; conflicts: c; deprecated)\n"
        );
    }
}
