/*
 * services/membership/service/validation.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::structs::MembershipApplicationStatus;
use super::{
    DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE,
    MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS, MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS,
    MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS,
    MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS,
    MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS, MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS,
    MAX_MEMBERSHIP_MINIMUM_AGE, MIN_MEMBERSHIP_MINIMUM_AGE, MembershipService,
};
use crate::error::prelude::{Error, ErrorType, Result};
use time::{Date, Duration, Month, OffsetDateTime};

fn normalize_passcode_match_text(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

impl MembershipService {
    pub fn validate_application_comment(comment: &str) -> Result<Option<&str>> {
        let trimmed = comment.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS {
            return Err(Error::new(
                format!(
                    "membership application comment is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed))
    }

    pub fn validate_application_reply(reply: &str) -> Result<&str> {
        let char_count = reply.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS {
            return Err(Error::new(
                format!(
                    "membership application reply is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(reply)
    }

    pub fn validate_application_passcode(
        passcode: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(trimmed) = passcode.map(str::trim).filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS {
            return Err(Error::new(
                format!(
                    "membership application passcode is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed.to_owned()))
    }

    pub fn validate_application_decline_message(
        message: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(trimmed) = message.map(str::trim).filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS {
            return Err(Error::new(
                format!(
                    "membership application decline message is {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed.to_owned()))
    }

    pub fn application_matches_passcode(
        comment: &str,
        required_passcode: Option<&str>,
    ) -> bool {
        let Some(passcode) = required_passcode else {
            return true;
        };
        let normalized_passcode = normalize_passcode_match_text(passcode);
        if normalized_passcode.is_empty() {
            return true;
        }
        let normalized_comment = normalize_passcode_match_text(comment);
        normalized_comment.contains(&normalized_passcode)
    }

    pub fn evaluate_application_passcode(
        required_passcode: Option<&str>,
        decline_message: Option<&str>,
        comment: &str,
    ) -> Option<String> {
        if Self::application_matches_passcode(comment, required_passcode) {
            return None;
        }
        Some(
            decline_message
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE)
                .to_owned(),
        )
    }

    pub fn validate_minimum_age(minimum_age: Option<i16>) -> Result<Option<i16>> {
        let Some(age) = minimum_age else {
            return Ok(None);
        };
        if !(MIN_MEMBERSHIP_MINIMUM_AGE..=MAX_MEMBERSHIP_MINIMUM_AGE).contains(&age) {
            return Err(Error::new(
                format!(
                    "membership minimum age must be between {MIN_MEMBERSHIP_MINIMUM_AGE} and {MAX_MEMBERSHIP_MINIMUM_AGE}"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(age))
    }

    pub fn validate_application_cooldown_days(days: Option<i32>) -> Result<Option<i32>> {
        let Some(days) = days else {
            return Ok(None);
        };
        if days <= 0 || days > MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS {
            return Err(Error::new(
                format!(
                    "membership application cooldown days must be between 1 and {MAX_MEMBERSHIP_APPLICATION_COOLDOWN_DAYS}"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(days))
    }

    pub fn validate_application_instructions(
        instructions: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(trimmed) = instructions.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        let char_count = trimmed.chars().count();
        if char_count > MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS {
            return Err(Error::new(
                format!(
                    "membership application instructions are {char_count} characters, which exceeds the maximum of {MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS} characters"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(trimmed.to_owned()))
    }

    pub fn validate_required_read_page(slug: Option<&str>) -> Result<Option<String>> {
        let Some(raw) = slug else {
            return Ok(None);
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let mut normalized = trimmed.to_owned();
        wikidot_normalize::normalize(&mut normalized);
        if normalized.is_empty() {
            return Err(Error::new(
                "required read page slug is invalid",
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(Some(normalized))
    }

    pub fn has_acknowledged_required_read_page(
        required_read_page: Option<&str>,
        required_page_read: bool,
    ) -> bool {
        match required_read_page.map(str::trim) {
            Some(slug) if !slug.is_empty() => required_page_read,
            _ => true,
        }
    }

    /// Computes the calendar date on which a user born on `birthday` reaches
    /// `minimum_age` full years. For Feb 29 birthdays in non-leap target years,
    /// eligibility starts on March 1 so the user has strictly reached the required age.
    pub fn eligible_date_for_minimum_age(
        birthday: Date,
        minimum_age: i16,
    ) -> Option<Date> {
        if minimum_age <= 0 {
            return Some(birthday);
        }
        let target_year = birthday.year().checked_add(i32::from(minimum_age))?;
        if let Ok(date) =
            Date::from_calendar_date(target_year, birthday.month(), birthday.day())
        {
            return Some(date);
        }
        if birthday.month() == Month::February && birthday.day() == 29 {
            return Date::from_calendar_date(target_year, Month::March, 1).ok();
        }
        None
    }

    /// Returns `Some(banned_until)` if the applicant is younger than `minimum_age`
    /// on `today`, or `None` if they already satisfy the requirement.
    pub fn calculate_age_requirement_ban_until(
        birthday: Date,
        minimum_age: i16,
        today: Date,
    ) -> Option<Date> {
        let eligible_date = Self::eligible_date_for_minimum_age(birthday, minimum_age)?;
        (today < eligible_date).then_some(eligible_date)
    }

    pub fn is_application_cooldown_active(
        previous_status: MembershipApplicationStatus,
        last_reviewed_at: Option<OffsetDateTime>,
        cooldown_days: Option<i32>,
        current_time: OffsetDateTime,
    ) -> bool {
        if previous_status != MembershipApplicationStatus::Declined {
            return false;
        }
        let Some(days) = cooldown_days.filter(|&d| d > 0) else {
            return false;
        };
        let Some(reviewed_at) = last_reviewed_at else {
            return false;
        };
        current_time - reviewed_at < Duration::days(i64::from(days))
    }
}
