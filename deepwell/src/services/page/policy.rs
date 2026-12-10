/*
 * services/page/policy.rs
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

use crate::error::prelude::{Error, ErrorType, Result};

pub fn check_new_category_creation_allowed(
    restrict_new_category_creation: bool,
    category_exists: bool,
    category_slug: &str,
    actor_is_moderator: bool,
) -> Result<()> {
    if !restrict_new_category_creation
        || category_exists
        || category_slug == "_default"
        || actor_is_moderator
    {
        return Ok(());
    }

    bail!(Error::new(
        format!(
            "creating page in new category '{}' is restricted to moderators",
            category_slug,
        ),
        ErrorType::PageCategoryCreationRestricted,
    ));
}

pub fn deletion_message_recipients(
    creator_user_id: Option<i64>,
    attribution_user_ids: &[i64],
    deleting_user_id: i64,
) -> Vec<i64> {
    let mut recipients = Vec::new();
    if let Some(creator_id) = creator_user_id
        && creator_id != deleting_user_id
    {
        recipients.push(creator_id);
    }
    for &author_id in attribution_user_ids {
        if author_id != deleting_user_id && !recipients.contains(&author_id) {
            recipients.push(author_id);
        }
    }
    recipients
}

pub fn should_show_deletion_message(
    creator_user_id: Option<i64>,
    attribution_user_ids: &[i64],
    deleting_user_id: i64,
) -> bool {
    !deletion_message_recipients(creator_user_id, attribution_user_ids, deleting_user_id)
        .is_empty()
}

pub fn validate_deletion_message(
    require_deletion_message: bool,
    recipients: &[i64],
    message: Option<&str>,
) -> Result<Option<String>> {
    if recipients.is_empty() {
        return Ok(None);
    }

    let trimmed = message.map(str::trim).filter(|text| !text.is_empty());
    match trimmed {
        Some(text) => Ok(Some(text.to_owned())),
        None if require_deletion_message => bail!(Error::new(
            "site requires sending a message to the page author(s) on deletion",
            ErrorType::PageDeletionMessageRequired,
        )),
        None => Ok(None),
    }
}

pub fn format_deletion_message_subject(page_title: &str, page_slug: &str) -> String {
    let trimmed_title = page_title.trim();
    if trimmed_title.is_empty() {
        format!("Page deleted: {}", page_slug)
    } else {
        format!("Page deleted: {} ({})", trimmed_title, page_slug)
    }
}

pub fn format_deletion_message_wikitext(
    message: &str,
    page_slug: &str,
    pre_deletion_revision_id: i64,
) -> String {
    let slug_path = page_slug.trim_start_matches('/');
    format!(
        "{}\n\n---\nFull wikitext at time of deletion: [/{slug}?revision={rev}#page-source View page source]",
        message.trim(),
        slug = slug_path,
        rev = pre_deletion_revision_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_category_creation_allows_when_unrestricted_or_existing_or_default_or_mod() {
        assert!(
            check_new_category_creation_allowed(false, false, "uiu-file", false).is_ok()
        );
        assert!(
            check_new_category_creation_allowed(true, true, "uiu-file", false).is_ok()
        );
        assert!(
            check_new_category_creation_allowed(true, false, "_default", false).is_ok()
        );
        assert!(
            check_new_category_creation_allowed(true, false, "uiu-file", true).is_ok()
        );
    }

    #[test]
    fn new_category_creation_blocks_regular_member_when_restricted() {
        let err = check_new_category_creation_allowed(true, false, "uiu-file", false)
            .expect_err("non-moderator creating a new category should fail");
        assert_eq!(err.error_type, ErrorType::PageCategoryCreationRestricted);
    }

    #[test]
    fn deletion_message_recipients_excludes_deleter_and_deduplicates() {
        assert!(deletion_message_recipients(Some(10), &[], 10).is_empty());
        assert!(!should_show_deletion_message(Some(10), &[], 10));

        // Non-creator deleting solo-authored page
        assert_eq!(deletion_message_recipients(Some(10), &[], 99), vec![10]);
        assert!(should_show_deletion_message(Some(10), &[], 99));

        // Creator deleting co-authored page notifies co-authors only
        assert_eq!(
            deletion_message_recipients(Some(10), &[10, 20, 30, 20], 10),
            vec![20, 30]
        );
        assert!(should_show_deletion_message(Some(10), &[10, 20], 10));

        // Staff deleting co-authored page notifies creator + all co-authors without duplicates
        assert_eq!(
            deletion_message_recipients(Some(10), &[20, 10, 30], 99),
            vec![10, 20, 30]
        );
    }

    #[test]
    fn validate_deletion_message_enforces_site_requirement_only_with_recipients() {
        // Self-deletion of solo page never requires message
        assert_eq!(validate_deletion_message(true, &[], None).unwrap(), None);
        assert_eq!(
            validate_deletion_message(true, &[], Some("   ")).unwrap(),
            None
        );

        // Optional when site does not require it
        assert_eq!(validate_deletion_message(false, &[10], None).unwrap(), None);
        assert_eq!(
            validate_deletion_message(false, &[10], Some("  Deleted per policy  "))
                .unwrap(),
            Some(String::from("Deleted per policy"))
        );

        // Required when site mandates it and there are author recipients
        let err = validate_deletion_message(true, &[10], Some("   "))
            .expect_err("blank message should be rejected when required");
        assert_eq!(err.error_type, ErrorType::PageDeletionMessageRequired);
    }

    #[test]
    fn deletion_message_formatting_includes_source_revision_link() {
        assert_eq!(
            format_deletion_message_subject("SCP-999", "scp-999"),
            "Page deleted: SCP-999 (scp-999)"
        );
        assert_eq!(
            format_deletion_message_subject("   ", "scp-999"),
            "Page deleted: scp-999"
        );

        let body =
            format_deletion_message_wikitext("Failed voting threshold.", "scp-999", 42);
        assert!(body.contains("Failed voting threshold."));
        assert!(body.contains("/scp-999?revision=42#page-source"));
    }
}
