/*
 * services/email/mod.rs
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

mod email_token;
mod mailer;
mod service;
mod structs;
mod template;

pub use email_token::{
    EmailTokenPurpose, EmailTokenService, GrantTokenPurpose, IssueEmailToken,
    IssueEmailTokenOutcome, IssuedEmailToken, LinkTokenPurpose, OneTimeCodeAuthority,
    RedeemedEmailToken, RedeemedGrantToken, RedeemedLinkToken, RedeemedOneTimeCode,
};
pub use mailer::EmailMailer;
pub use service::EmailService;
pub(crate) use service::check_email_nfkc;
pub use structs::{
    EmailClassification, EmailSender, EmailValidationOutput, InvitationEmail,
    MailFormMessage, SendEmail, SendEmailOutput,
};
pub use template::{
    DEFAULT_SERVICE_NAME, EmailAction, EmailNotificationView, EmailUnsubscribe,
    RenderedEmail, render_mjml,
};
