/*
 * services/email/service.rs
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

use super::structs::{
    EmailClassification, EmailProviderClassification, EmailValidationOutput,
    InvitationEmail, MailCheckFailureResponse, MailCheckResponse,
    MailCheckSuccessResponse, MailFormMessage,
};
use super::template::{
    DEFAULT_SERVICE_NAME, EmailAction, EmailNotificationView, RenderedEmail,
};
use super::{
    EmailSender, EmailTokenPurpose, IssuedEmailToken, SendEmail, SendEmailOutput,
};
use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::locales::Localizations;
use crate::runtime::ServerState;
use crate::services::user::UpdateUserBody;
use crate::services::{DomainService, ServiceContext, UserService};
use crate::types::{Maybe, Reference};
use crate::utils::{
    contains_invisible_format_characters, parse_locales, strip_fluent_control_chars,
};
use fluent::{FluentArgs, FluentValue};
use missive::{Address, DeliveryResult, Email};
use std::net::IpAddr;
use unic_langid::LanguageIdentifier;
use unicode_normalization::is_nfkc;

#[derive(Debug)]
pub struct EmailService;

impl EmailService {
    pub fn is_well_formed_address(email: &str) -> bool {
        is_well_formed_email(email)
    }

    pub async fn validate(
        ctx: &ServiceContext<'_>,
        email: &str,
    ) -> Result<EmailValidationOutput> {
        match Self::validate_when_available(ctx, email).await? {
            Some(output) => Ok(output),
            None => bail!(Error::new(
                format!("failed to validate email '{email}', MailCheck is unavailable"),
                ErrorType::RateLimited,
            )),
        }
    }

    pub async fn validate_when_available(
        ctx: &ServiceContext<'_>,
        email: &str,
    ) -> Result<Option<EmailValidationOutput>> {
        if email.is_empty() {
            bail!(Error::new(
                "cannot validate empty email string",
                ErrorType::BadRequest,
            ));
        }

        if !is_well_formed_email(email) {
            bail!(Error::new(
                "email address is not well formed",
                ErrorType::InvalidEmail,
            ));
        }

        let response = if ctx.config().mock_mailcheck {
            warn!(
                "Using mocked MailCheck! This is fine for tests, but don't do this in prod!"
            );
            Self::mock_mailcheck(email)
        } else {
            match Self::request_mailcheck(ctx.state(), email).await {
                Ok(response) => response,
                Err(error) => {
                    warn!("MailCheck API unavailable, email not validated: {error:?}");
                    return Ok(None);
                }
            }
        };

        Ok(Self::mailcheck_verdict(response)?.map(Self::classify))
    }

    fn mailcheck_verdict(
        response: MailCheckResponse,
    ) -> Result<Option<MailCheckSuccessResponse>> {
        match response {
            MailCheckResponse::Success(data) if data.status == 200 => Ok(Some(data)),
            MailCheckResponse::Success(data) => {
                warn!(
                    "MailCheck API returned non-success status {} with no error message, email not validated",
                    data.status,
                );
                Ok(None)
            }

            MailCheckResponse::Failure(MailCheckFailureResponse {
                status: 400,
                error,
            }) => {
                warn!("MailCheck API rejected the email address: {}", error);
                bail!(Error::new(
                    format!("MailCheck API rejected the email address: {error}"),
                    ErrorType::InvalidEmail,
                ));
            }

            MailCheckResponse::Failure(MailCheckFailureResponse { status, error }) => {
                warn!(
                    "MailCheck API returned error status {}, email not validated: {}",
                    status, error,
                );
                Ok(None)
            }
        }
    }

    fn classify(mailcheck: MailCheckSuccessResponse) -> EmailValidationOutput {
        let mut valid = true;
        let mut classification = EmailClassification::Normal;
        let mut provider_classification = EmailProviderClassification::KnownProvider;
        let mut normalized_email = None;

        if mailcheck.role_account {
            classification = EmailClassification::Role;
        }

        if mailcheck.email != mailcheck.normalized_email {
            classification = EmailClassification::Alias;
            normalized_email = Some(mailcheck.normalized_email);
        }

        if mailcheck.disposable {
            valid = false;
            classification = EmailClassification::Disposable;
        }

        if !mailcheck.mx {
            valid = false;
            classification = EmailClassification::Invalid;
        }

        if mailcheck.spam {
            valid = false;
            classification = EmailClassification::Spam;
        }

        if mailcheck.mx_providers.is_empty() {
            if !mailcheck.mx {
                provider_classification = EmailProviderClassification::NoProvider;
            } else if mailcheck.public_domain {
                provider_classification = EmailProviderClassification::PublicEmail;
            } else {
                provider_classification = EmailProviderClassification::SelfHosted;
            }
        }

        EmailValidationOutput {
            valid,
            classification,
            provider_classification,
            email: mailcheck.email,
            normalized_email,
            domain: mailcheck.domain,
            domain_age_in_days: mailcheck.domain_age_in_days,
            mx: mailcheck.mx,
            mx_records: mailcheck.mx_records,
            mx_providers: mailcheck.mx_providers,
            disposable: mailcheck.disposable,
            public_domain: mailcheck.public_domain,
            relay_domain: mailcheck.relay_domain,
            role_account: mailcheck.role_account,
            spam: mailcheck.spam,
            did_you_mean: mailcheck.did_you_mean,
        }
    }

    async fn request_mailcheck(
        state: ServerState,
        email: &str,
    ) -> Result<MailCheckResponse> {
        let request_url = format!("https://api.mailcheck.ai/email/{email}");
        let make_error = || {
            Error::new(
                format!(
                    "failed to send HTTP request to MailCheck API for email '{email}'"
                ),
                ErrorType::EmailVerification,
            )
        };

        let response = state
            .mailcheck_api_client
            .get(request_url)
            .send()
            .await
            .or_raise(make_error)?
            .json::<MailCheckResponse>()
            .await
            .or_raise(make_error)?;

        Ok(response)
    }

    fn mock_mailcheck(email: &str) -> MailCheckResponse {
        #[derive(Debug, Copy, Clone, PartialEq, Eq)]
        enum EmailType {
            Normal,
            DidYouMean(&'static str),
            Disposable,
            Relay,
            Private,
            Spam,
            Invalid,
        }

        let (user, domain, email_type) = match email.split_once('@') {
            None => (email, "", EmailType::Invalid),
            Some((user, domain)) => {
                let email_type = match domain {
                    "gmial.com" => EmailType::DidYouMean("gmail.com"),
                    "yaho.com" => EmailType::DidYouMean("yahoo.com"),
                    "disposable.com" => EmailType::Disposable,
                    "forwarding.com" => EmailType::Relay,
                    "private.me" => EmailType::Private,
                    "spam.xxx" => EmailType::Spam,
                    "invalid.com" => EmailType::Invalid,
                    _ => EmailType::Normal,
                };
                (user, domain, email_type)
            }
        };

        let normalized_user = match user.split_once('+') {
            Some((user, _)) => user,
            None => user,
        };

        MailCheckResponse::Success(MailCheckSuccessResponse {
            status: 200,
            email: str!(email),
            normalized_email: format!("{normalized_user}@{domain}"),
            domain: str!(domain),
            domain_age_in_days: Some(1000),
            mx: email_type != EmailType::Invalid,
            mx_records: vec![],
            mx_providers: vec![],
            disposable: email_type == EmailType::Disposable,
            public_domain: email_type != EmailType::Private,
            relay_domain: email_type == EmailType::Relay,
            role_account: matches!(user, "admin" | "support" | "info"),
            spam: email_type == EmailType::Spam,
            did_you_mean: if let EmailType::DidYouMean(fixed_domain) = email_type {
                Some(format!("{user}@{fixed_domain}"))
            } else {
                None
            },
        })
    }

    pub async fn send_token_email(
        ctx: &ServiceContext<'_>,
        to_email: &str,
        purpose: EmailTokenPurpose,
        issued: &IssuedEmailToken,
        locales: &[String],
    ) {
        let rendered = match Self::token_email_content(ctx, purpose, issued, locales) {
            Ok(content) => content,
            Err(error) => {
                warn!(
                    "Failed to compose {} token email for '{}': {error:?}",
                    purpose.as_str(),
                    to_email,
                );
                return;
            }
        };

        let email = SendEmail {
            sender: EmailSender::Automation,
            recipient: to_email,
            subject: &rendered.subject,
            text_body: &rendered.text_body,
            html_body: Some(&rendered.html_body),
        };

        if let Err(error) = Self::send(ctx, email).await {
            warn!(
                "Failed to send {} token email to '{}': {error:?}",
                purpose.as_str(),
                to_email,
            );
        }
    }

    pub async fn send_one_time_code_email(
        ctx: &ServiceContext<'_>,
        to_email: &str,
        issued: &IssuedEmailToken,
        locales: &[String],
    ) {
        Self::send_token_email(
            ctx,
            to_email,
            EmailTokenPurpose::OneTimeCode,
            issued,
            locales,
        )
        .await;
    }

    pub async fn verify_user_email(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        ip_address: IpAddr,
    ) -> Result<()> {
        UserService::update(
            ctx,
            Reference::Id(user_id),
            ip_address,
            UpdateUserBody {
                email_verified: Maybe::Set(true),
                ..Default::default()
            },
        )
        .await
        .or_raise(|| Error::new("failed to mark email verified", ErrorType::User))?;
        Ok(())
    }

    pub async fn send_notification_email(
        ctx: &ServiceContext<'_>,
        sender: EmailSender,
        recipient: &str,
        view: &EmailNotificationView,
    ) -> Result<SendEmailOutput> {
        let rendered = view.render()?;
        Self::send(
            ctx,
            SendEmail {
                sender,
                recipient,
                subject: &rendered.subject,
                text_body: &rendered.text_body,
                html_body: Some(&rendered.html_body),
            },
        )
        .await
    }

    pub async fn send_invitation_email(
        ctx: &ServiceContext<'_>,
        invitation: InvitationEmail<'_>,
        locales: &[String],
    ) {
        let rendered = match Self::invitation_email_content(ctx, &invitation, locales) {
            Ok(content) => content,
            Err(error) => {
                warn!(
                    "Failed to compose invitation email for '{}': {error:?}",
                    invitation.recipient_email,
                );
                return;
            }
        };

        let email = SendEmail {
            sender: EmailSender::Automation,
            recipient: invitation.recipient_email,
            subject: &rendered.subject,
            text_body: &rendered.text_body,
            html_body: Some(&rendered.html_body),
        };

        if let Err(error) = Self::send(ctx, email).await {
            warn!(
                "Failed to send invitation email to '{}': {error:?}",
                invitation.recipient_email,
            );
        }
    }

    fn invitation_email_content(
        ctx: &ServiceContext<'_>,
        invitation: &InvitationEmail<'_>,
        locales: &[String],
    ) -> Result<RenderedEmail> {
        Self::render_invitation_email(ctx.localization(), invitation, locales)
    }

    pub fn render_invitation_email(
        localization: &Localizations,
        invitation: &InvitationEmail<'_>,
        locales: &[String],
    ) -> Result<RenderedEmail> {
        let languages = Self::token_locales(locales)?;
        let lang = languages
            .first()
            .map(ToString::to_string)
            .unwrap_or_else(|| str!("en"));
        let mut args = FluentArgs::new();
        args.set(
            "recipient_name",
            FluentValue::from(invitation.recipient_name),
        );
        args.set("sender_name", FluentValue::from(invitation.sender_name));
        args.set("site_name", FluentValue::from(invitation.site_name));

        let translate = |attribute: &str| -> Result<String> {
            let key = format!("emails-invitation.{attribute}");
            let value = localization.translate(&languages, &key, &args)?;
            Ok(Self::plain_text(&value))
        };

        let subject = translate("subject")?;
        let greeting = translate("greeting")?;
        let intro = translate("intro")?;
        let action = translate("action")?;
        let outro = translate("outro")?;
        let copy_hint = Self::translate_copy_hint(localization, &languages, &action);

        let message = invitation.message.trim();
        let view = EmailNotificationView {
            lang,
            service_name: str!(DEFAULT_SERVICE_NAME),
            subject,
            greeting,
            intro,
            message: (!message.is_empty()).then(|| message.to_owned()),
            code: None,
            action: Some(EmailAction {
                label: action,
                url: invitation.url.to_owned(),
                copy_hint,
            }),
            expires: None,
            outro,
            unsubscribe: None,
        };
        view.render()
    }

    fn token_email_content(
        ctx: &ServiceContext<'_>,
        purpose: EmailTokenPurpose,
        issued: &IssuedEmailToken,
        locales: &[String],
    ) -> Result<RenderedEmail> {
        Self::render_token_email(
            ctx.localization(),
            ctx.config(),
            purpose,
            issued,
            locales,
        )
    }

    pub fn render_token_email(
        localization: &Localizations,
        config: &Config,
        purpose: EmailTokenPurpose,
        issued: &IssuedEmailToken,
        locales: &[String],
    ) -> Result<RenderedEmail> {
        let (key, path, include_code, expiry_minutes) = match purpose {
            EmailTokenPurpose::VerifyEmail => {
                ("emails-verify-email", Some("/-/verify-email/"), false, None)
            }
            EmailTokenPurpose::ResetPassword => (
                "emails-reset-password",
                Some("/-/reset/"),
                false,
                Some(purpose.ttl_for_config(config).whole_minutes()),
            ),
            EmailTokenPurpose::DeleteConfirm => (
                "emails-delete-account",
                Some("/-/delete-account/"),
                false,
                None,
            ),
            EmailTokenPurpose::ResetGrant => ("emails-reset-grant", None, false, None),
            EmailTokenPurpose::DeleteGrant => ("emails-delete-grant", None, false, None),
            EmailTokenPurpose::OneTimeCode => (
                "emails-one-time-code",
                None,
                true,
                Some(purpose.ttl_for_config(config).whole_minutes()),
            ),
        };

        let languages = Self::token_locales(locales)?;
        let lang = languages
            .first()
            .map(ToString::to_string)
            .unwrap_or_else(|| str!("en"));
        let mut args = FluentArgs::new();
        if let Some(minutes) = expiry_minutes {
            args.set("count", FluentValue::from(minutes));
        }

        let translate = |attribute: &str| -> Result<String> {
            let key = format!("{key}.{attribute}");
            let value = localization.translate(&languages, &key, &args)?;
            Ok(Self::plain_text(&value))
        };

        let subject = translate("subject")?;
        let greeting = translate("greeting")?;
        let intro = translate("intro")?;
        let outro = translate("outro")?;
        let action_label = translate("action").ok();
        let expires = translate("expires").ok();

        let action = match (action_label, path) {
            (Some(label), Some(path)) => {
                let origin = DomainService::preferred_https_origin_for_domain(
                    config,
                    &config.main_domain_no_dot,
                );
                let copy_hint =
                    Self::translate_copy_hint(localization, &languages, &label);
                Some(EmailAction {
                    label,
                    url: format!("{origin}{path}{}", issued.token),
                    copy_hint,
                })
            }
            _ => None,
        };

        let view = EmailNotificationView {
            lang,
            service_name: str!(DEFAULT_SERVICE_NAME),
            subject,
            greeting,
            intro,
            message: None,
            code: include_code.then(|| issued.token.clone()),
            action,
            expires,
            outro,
            unsubscribe: None,
        };
        view.render()
    }

    fn translate_copy_hint(
        localization: &Localizations,
        languages: &[LanguageIdentifier],
        action_label: &str,
    ) -> Option<String> {
        let mut args = FluentArgs::new();
        args.set("action", FluentValue::from(action_label));
        localization
            .translate(languages, "emails-unsubscribe.copy", &args)
            .ok()
            .map(|value| Self::plain_text(&value))
    }

    fn token_locales(locales: &[String]) -> Result<Vec<LanguageIdentifier>> {
        let mut languages = parse_locales(locales)?;
        let english: LanguageIdentifier = "en".parse().expect("valid locale");
        if !languages.contains(&english) {
            languages.push(english);
        }
        Ok(languages)
    }

    fn plain_text(value: &str) -> String {
        let mut text = value.to_string();
        strip_fluent_control_chars(&mut text);
        text
    }

    pub async fn send_mail_form_message(message: &MailFormMessage) {
        info!(
            "MailForm submission recorded, NOT delivered (local sink): \
             to='{}', title='{}', body='{}'",
            message.recipients, message.title, message.body,
        );
    }

    /// Sends an email using the configured email provider.
    ///
    /// When the provider is `local` (i.e. local development and tests),
    /// then nothing is actually sent, and the email is only stored in memory.
    /// See `EmailMailer`.
    pub async fn send(
        ctx: &ServiceContext<'_>,
        SendEmail {
            sender,
            recipient,
            subject,
            text_body,
            html_body,
        }: SendEmail<'_>,
    ) -> Result<SendEmailOutput> {
        // The mailer doesn't check that addresses are well-formed, so do that here.
        // This is only a syntax check. See validate() for checking deliverability.
        let to_address = Address::parse(recipient).or_raise(|| {
            Error::new(
                format!("cannot send email, invalid recipient address '{recipient}'"),
                ErrorType::BadRequest,
            )
        })?;

        if subject.trim().is_empty() {
            bail!(Error::new(
                "cannot send email, subject is empty",
                ErrorType::BadRequest,
            ));
        }

        if text_body.trim().is_empty() {
            bail!(Error::new(
                "cannot send email, body is empty",
                ErrorType::BadRequest,
            ));
        }

        let config = ctx.config();
        let from_address = match sender {
            EmailSender::Automation => &config.automation_email,
            EmailSender::Notification => &config.notification_email,
            EmailSender::Newsletter => &config.newsletter_email,
        };

        let from_address = Address::parse(from_address).or_raise(|| {
            Error::new(
                format!(
                    "cannot send email, configured {sender:?} sender address '{from_address}' is invalid",
                ),
                ErrorType::EmailSend,
            )
        })?;

        let mailer = ctx.email_mailer();
        info!(
            "Sending email from '{from_address}' to '{recipient}' via {}",
            mailer.provider_name(),
        );

        let mut email = Email::new()
            .from(from_address)
            .to(to_address)
            .subject(subject)
            .text_body(text_body);

        if let Some(html_body) = html_body {
            email = email.html_body(html_body);
        }

        let DeliveryResult { message_id, .. } =
            mailer.deliver(email).await.or_raise(|| {
                Error::new(
                    format!("failed to send email to '{recipient}'"),
                    ErrorType::EmailSend,
                )
            })?;

        debug!("Sent email to '{recipient}', message ID {message_id}");
        Ok(SendEmailOutput { message_id })
    }
}

pub(crate) fn check_email_nfkc(email: &str) -> Result<()> {
    if !is_nfkc(email) {
        error!("User email is not in Unicode NFKC form");
        bail!(Error::new(
            "cannot use email, it is not in Unicode NFKC form",
            ErrorType::InvalidEmail,
        ));
    }

    Ok(())
}

pub(crate) fn is_well_formed_email(email: &str) -> bool {
    if email.chars().any(|c| c.is_whitespace() || c.is_control())
        || contains_invisible_format_characters(email)
        || !is_nfkc(email)
    {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.split('.').all(|label| !label.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::user::Model as UserModel;
    use crate::runtime::ServerStateInner;
    use crate::services::context::test_state::sample_user;
    use crate::services::user::test_support::Script;
    use missive::StoredEmail;
    use rustls::crypto::aws_lc_rs::sign::any_eddsa_type;
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    use rustls::sign::{CertifiedKey, SingleCertAndKey};
    use rustls::{ServerConfig, ServerConnection, Stream};
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::Arc;

    fn mailcheck_answer(email: &str) -> MailCheckSuccessResponse {
        EmailService::mailcheck_verdict(EmailService::mock_mailcheck(email))
            .unwrap()
            .expect("MailCheck answered")
    }

    fn failure(status: u16) -> MailCheckResponse {
        MailCheckResponse::Failure(MailCheckFailureResponse {
            status,
            error: str!("error"),
        })
    }

    #[test]
    fn invisible_format_characters_are_not_well_formed() {
        assert!(!is_well_formed_email("format-ma\u{200c}il@example.invalid"));
        assert!(!is_well_formed_email("\u{feff}format-mail@example.invalid"));
        assert!(is_well_formed_email("ユーザー+tag@example.invalid"));
    }

    #[test]
    fn an_unanswered_mailcheck_leaves_the_email_unvalidated() {
        for status in [429, 500, 503] {
            assert!(
                EmailService::mailcheck_verdict(failure(status))
                    .unwrap()
                    .is_none(),
                "status {status}",
            );
        }

        let answer = MailCheckSuccessResponse {
            status: 503,
            ..mailcheck_answer("someone@gmail.com")
        };
        assert!(
            EmailService::mailcheck_verdict(MailCheckResponse::Success(answer))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn only_well_formed_addresses_can_be_stored_unvalidated() {
        for email in [
            "someone@gmail.com",
            "a.b+c@sub.example.org",
            "admin@wikijump",
        ] {
            assert!(EmailService::is_well_formed_address(email), "{email}");
        }
        for email in [
            "not-an-email",
            "@example.com",
            "someone@",
            "some one@example.com",
            "a@b@example.com",
            "someone@example..com",
            "someone@.example.com",
            "ｎｆｋｃ@example.invalid",
            "user＠example.invalid",
            "ﬁsh@example.invalid",
        ] {
            assert!(!EmailService::is_well_formed_address(email), "{email}");
        }
    }

    #[test]
    fn token_locales_keep_the_english_fallback() {
        let parsed =
            EmailService::token_locales(&[]).expect("empty locales should parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].to_string(), "en");

        let locales = ["ko".to_owned()];
        let parsed = EmailService::token_locales(&locales).expect("locales should parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].to_string(), "ko");
        assert_eq!(parsed[1].to_string(), "en");

        let locales = ["en".to_owned(), "fr".to_owned()];
        let parsed = EmailService::token_locales(&locales).expect("locales should parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].to_string(), "en");
        assert_eq!(parsed[1].to_string(), "fr");
    }

    #[test]
    fn a_mailcheck_verdict_is_still_enforced() {
        let rejected = EmailService::mailcheck_verdict(failure(400)).unwrap_err();
        assert!(
            format!("{rejected:?}").contains("MailCheck API rejected the email address")
        );
    }

    #[tokio::test]
    async fn localized_mjml_token_and_one_time_code_emails_render() {
        let config = Config::integration_testing();
        let localization = Localizations::open(&config.localization_path)
            .await
            .expect("locales should load");

        let verify_token = IssuedEmailToken {
            token: str!("verify-token-example"),
            expires_at: crate::utils::now() + time::Duration::hours(24),
        };
        let verify_en = EmailService::render_token_email(
            &localization,
            &config,
            EmailTokenPurpose::VerifyEmail,
            &verify_token,
            &[str!("en")],
        )
        .expect("en verify email should render");
        assert_eq!(verify_en.subject, "Verify Email Address");
        assert!(
            verify_en
                .text_body
                .contains("https://wikijump.com/-/verify-email/verify-token-example")
        );
        assert!(verify_en.html_body.contains("<!doctype html>"));
        assert!(
            verify_en
                .html_body
                .contains("https://wikijump.com/-/verify-email/verify-token-example")
        );

        let otp_token = IssuedEmailToken {
            token: str!("739204"),
            expires_at: crate::utils::now() + time::Duration::minutes(10),
        };
        for (locale, expected_subject) in [
            ("en", "Your One-Time Verification Code"),
            ("ja", "ワンタイム認証コード"),
            ("ko", "일회용 인증 코드"),
            ("pl", "Twój jednorazowy kod weryfikacyjny"),
            ("vi", "Mã xác minh một lần của bạn"),
            ("zh-Hans", "您的一次性验证码"),
        ] {
            let rendered = EmailService::render_token_email(
                &localization,
                &config,
                EmailTokenPurpose::OneTimeCode,
                &otp_token,
                &[locale.to_owned()],
            )
            .expect(locale);
            assert_eq!(rendered.subject, expected_subject, "locale {locale}");
            assert!(rendered.text_body.contains("739204"), "locale {locale}");
            assert!(rendered.html_body.contains("739204"), "locale {locale}");
            assert!(
                rendered.html_body.contains("<!doctype html>"),
                "locale {locale}"
            );
            assert!(!rendered.text_body.contains("/-/"), "locale {locale}");
        }

        let invitation = InvitationEmail {
            recipient_email: "invitee@example.invalid",
            recipient_name: "Invitee",
            sender_name: "Admin",
            site_name: "SCP-JP",
            message: "Welcome aboard!",
            url: "https://scp-jp.wikijump.com/-/invite/tok",
        };
        let rendered_invite = EmailService::render_invitation_email(
            &localization,
            &invitation,
            &[str!("ja")],
        )
        .expect("ja invitation email should render");
        assert!(rendered_invite.subject.contains("SCP-JP"));
        assert!(rendered_invite.text_body.contains("Welcome aboard!"));
        assert!(
            rendered_invite
                .html_body
                .contains("href=\"https://scp-jp.wikijump.com/-/invite/tok\"")
        );
    }

    #[test]
    fn mailcheck_answers_are_classified() {
        for (email, valid, classification, provider, normalized, suggestion) in [
            (
                "someone@gmail.com",
                true,
                EmailClassification::Normal,
                EmailProviderClassification::PublicEmail,
                None,
                None,
            ),
            (
                "someone+tag@gmail.com",
                true,
                EmailClassification::Alias,
                EmailProviderClassification::PublicEmail,
                Some("someone@gmail.com"),
                None,
            ),
            (
                "admin@forwarding.com",
                true,
                EmailClassification::Role,
                EmailProviderClassification::PublicEmail,
                None,
                None,
            ),
            (
                "someone@gmial.com",
                true,
                EmailClassification::Normal,
                EmailProviderClassification::PublicEmail,
                None,
                Some("someone@gmail.com"),
            ),
            (
                "someone@yaho.com",
                true,
                EmailClassification::Normal,
                EmailProviderClassification::PublicEmail,
                None,
                Some("someone@yahoo.com"),
            ),
            (
                "someone@private.me",
                true,
                EmailClassification::Normal,
                EmailProviderClassification::SelfHosted,
                None,
                None,
            ),
            (
                "someone@disposable.com",
                false,
                EmailClassification::Disposable,
                EmailProviderClassification::PublicEmail,
                None,
                None,
            ),
            (
                "someone@spam.xxx",
                false,
                EmailClassification::Spam,
                EmailProviderClassification::PublicEmail,
                None,
                None,
            ),
            (
                "someone@invalid.com",
                false,
                EmailClassification::Invalid,
                EmailProviderClassification::NoProvider,
                None,
                None,
            ),
            (
                "no-domain",
                false,
                EmailClassification::Invalid,
                EmailProviderClassification::NoProvider,
                Some("no-domain@"),
                None,
            ),
        ] {
            let output = EmailService::classify(mailcheck_answer(email));
            assert_eq!(output.valid, valid, "{email}");
            assert_eq!(output.classification, classification, "{email}");
            assert_eq!(output.provider_classification, provider, "{email}");
            assert_eq!(output.normalized_email.as_deref(), normalized, "{email}");
            assert_eq!(output.did_you_mean.as_deref(), suggestion, "{email}");
            assert_eq!(output.relay_domain, email.ends_with("@forwarding.com"));
        }
    }

    #[tokio::test]
    async fn malformed_addresses_are_refused_before_asking_mailcheck() {
        for (email, expected) in [
            ("", ErrorType::BadRequest),
            ("not-an-email", ErrorType::InvalidEmail),
            ("some one@example.com", ErrorType::InvalidEmail),
        ] {
            let (output, _) = Script::default()
                .run(async |ctx| EmailService::validate(ctx, email).await)
                .await;
            assert_eq!(output.unwrap_err().error_type, expected, "{email}");
        }
    }

    const MAILCHECK_ANSWER: &str = r#"{
        "status": 200,
        "email": "user@example.com",
        "normalized_email": "user@example.com",
        "domain": "example.com",
        "domain_age_in_days": null,
        "mx": true,
        "mx_records": [{"hostname": "mx.example.com", "priority": 10}],
        "mx_providers": [{"slug": "example", "type": "hosting", "grade": "basic"}],
        "disposable": false,
        "public_domain": false,
        "relay_domain": false,
        "role_account": false,
        "spam": false,
        "did_you_mean": null
    }"#;

    /// Sends MailCheck requests to a local TLS server that answers one of them with `body`.
    fn answer_mailcheck(server: &mut ServerStateInner, body: &'static str) {
        let header = hex::decode("302e020100300506032b657004220420").unwrap();
        let key = PrivatePkcs8KeyDer::from([header, vec![7; 32]].concat());
        let key = any_eddsa_type(&key).unwrap();
        let certificate = CertifiedKey::new(vec![CertificateDer::from(vec![0])], key);
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(SingleCertAndKey::from(certificate)));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut connection = ServerConnection::new(Arc::new(config)).unwrap();
            let mut stream = Stream::new(&mut connection, &mut socket);
            let mut request = [0; 4096];
            let length = stream.read(&mut request).unwrap();
            assert!(request[..length].starts_with(b"GET /email/user@example.com "));
            let length = body.len();
            let answer =
                format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n{body}");
            stream.write_all(answer.as_bytes()).unwrap();
        });
        server.config.mock_mailcheck = false;
        server.mailcheck_api_client = reqwest::Client::builder()
            .no_proxy()
            .resolve("api.mailcheck.ai", address)
            .tls_danger_accept_invalid_certs(true)
            .build()
            .unwrap();
    }

    #[tokio::test]
    async fn mailcheck_api_answer_decides_the_validation() {
        let (output, _) = Script::default()
            .configure(|server| answer_mailcheck(server, MAILCHECK_ANSWER))
            .run(async |ctx| EmailService::validate(ctx, "user@example.com").await)
            .await;
        let output = output.unwrap();
        assert!(output.valid);
        assert_eq!(output.classification, EmailClassification::Normal);
        assert_eq!(
            output.provider_classification,
            EmailProviderClassification::KnownProvider
        );
        assert_eq!(output.mx_records[0].hostname, "mx.example.com");
        assert_eq!(output.mx_providers[0].slug, "example");
    }

    #[tokio::test]
    async fn unreadable_mailcheck_answer_asks_the_user_to_try_again_later() {
        let (output, _) = Script::default()
            .configure(|server| answer_mailcheck(server, "<html></html>"))
            .run(async |ctx| EmailService::validate(ctx, "user@example.com").await)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::RateLimited);
    }

    fn mail() -> SendEmail<'static> {
        SendEmail {
            sender: EmailSender::Automation,
            recipient: "user@example.com",
            subject: "Subject",
            text_body: "Text",
            html_body: Some("<p>HTML</p>"),
        }
    }

    fn sent_emails(ctx: &ServiceContext<'_>) -> Vec<StoredEmail> {
        ctx.email_mailer().local_emails().unwrap()
    }

    #[tokio::test]
    async fn each_kind_of_mail_is_sent_from_its_configured_address() {
        for (sender, from, html_body) in [
            (
                EmailSender::Automation,
                "noreply@wikijump.com",
                Some("<p>HTML</p>"),
            ),
            (
                EmailSender::Notification,
                "notifications@wikijump.com",
                Some("<p>HTML</p>"),
            ),
            (EmailSender::Newsletter, "newsletter@wikijump.com", None),
        ] {
            let ((output, sent), _) = Script::default()
                .run(async |ctx| {
                    let mail = SendEmail {
                        sender,
                        html_body,
                        ..mail()
                    };
                    (EmailService::send(ctx, mail).await, sent_emails(ctx))
                })
                .await;
            assert_eq!(sent.len(), 1);
            assert_eq!(output.unwrap().message_id, sent[0].id);
            let email = &sent[0].email;
            assert_eq!(email.from_address().unwrap().email(), from);
            assert_eq!(email.to_addresses().len(), 1);
            assert_eq!(email.to_addresses()[0].email(), "user@example.com");
            assert_eq!(email.subject_line(), "Subject");
            assert_eq!(email.text_body_content(), Some("Text"));
            assert_eq!(email.html_body_content(), html_body);
        }
    }

    #[tokio::test]
    async fn incomplete_mail_is_refused_and_not_sent() {
        for (case, incomplete) in [
            (
                "recipient",
                SendEmail {
                    recipient: "not-an-address",
                    ..mail()
                },
            ),
            (
                "subject",
                SendEmail {
                    subject: " ",
                    ..mail()
                },
            ),
            (
                "body",
                SendEmail {
                    text_body: "\n",
                    ..mail()
                },
            ),
        ] {
            let ((output, sent), _) = Script::default()
                .run(async |ctx| {
                    (EmailService::send(ctx, incomplete).await, sent_emails(ctx))
                })
                .await;
            assert_eq!(
                output.unwrap_err().error_type,
                ErrorType::BadRequest,
                "{case}"
            );
            assert!(sent.is_empty(), "{case}");
        }
    }

    fn mailer_down() -> Script {
        Script::default()
            .configure(|server| server.email_mailer.set_local_failure(Some("down")))
    }

    #[tokio::test]
    async fn broken_sender_address_and_delivery_failures_are_reported() {
        let broken_sender = Script::default()
            .configure(|server| server.config.automation_email = str!("broken"));
        for script in [broken_sender, mailer_down()] {
            let ((output, sent), _) = script
                .run(async |ctx| {
                    (EmailService::send(ctx, mail()).await, sent_emails(ctx))
                })
                .await;
            assert_eq!(output.unwrap_err().error_type, ErrorType::EmailSend);
            assert!(sent.is_empty());
        }
    }

    fn issued_token(token: &str) -> IssuedEmailToken {
        IssuedEmailToken {
            token: str!(token),
            expires_at: crate::utils::now(),
        }
    }

    /// The address on a line of its own in the plain text body.
    fn linked_url(text: &str) -> Option<&str> {
        text.lines().find(|line| line.starts_with("https://"))
    }

    #[tokio::test]
    async fn token_email_carries_the_token_only_where_a_page_redeems_it() {
        for (purpose, subject, notice, link) in [
            (
                EmailTokenPurpose::VerifyEmail,
                "Verify Email Address",
                "If you did not create an account",
                Some("https://wikijump.com/-/verify-email/secret-token"),
            ),
            (
                EmailTokenPurpose::ResetPassword,
                "Password Reset Requested",
                "This password reset link will expire in 60 minutes.",
                Some("https://wikijump.com/-/reset/secret-token"),
            ),
            (
                EmailTokenPurpose::DeleteConfirm,
                "Confirm Account Deletion",
                "If you did not request account deletion",
                Some("https://wikijump.com/-/delete-account/secret-token"),
            ),
            (
                EmailTokenPurpose::ResetGrant,
                "Password Reset Approved",
                "this email contains no link to follow",
                None,
            ),
            (
                EmailTokenPurpose::DeleteGrant,
                "Account Deletion Approved",
                "this email contains no link to follow",
                None,
            ),
        ] {
            let (sent, _) = Script::default()
                .run(async |ctx| {
                    EmailService::send_token_email(
                        ctx,
                        "user@example.com",
                        purpose,
                        &issued_token("secret-token"),
                        &[str!("en")],
                    )
                    .await;
                    sent_emails(ctx)
                })
                .await;
            assert_eq!(sent.len(), 1, "{subject}");
            let email = &sent[0].email;
            assert_eq!(email.to_addresses()[0].email(), "user@example.com");
            assert_eq!(
                email.from_address().unwrap().email(),
                "noreply@wikijump.com"
            );
            assert_eq!(email.subject_line(), subject);
            let text = email.text_body_content().unwrap();
            let html = email.html_body_content().unwrap();
            assert!(text.contains(notice), "{text}");
            assert_eq!(linked_url(text), link);
            assert_eq!(text.contains("secret-token"), link.is_some());
            assert_eq!(html.contains("secret-token"), link.is_some());
        }
    }

    #[tokio::test]
    async fn one_time_code_email_shows_the_code_without_a_link() {
        let (sent, _) = Script::default()
            .run(async |ctx| {
                EmailService::send_one_time_code_email(
                    ctx,
                    "user@example.com",
                    &issued_token("739204"),
                    &[],
                )
                .await;
                sent_emails(ctx)
            })
            .await;
        let email = &sent[0].email;
        assert_eq!(email.to_addresses()[0].email(), "user@example.com");
        assert_eq!(email.subject_line(), "Your One-Time Verification Code");
        let text = email.text_body_content().unwrap();
        assert!(text.lines().any(|line| line == "739204"), "{text}");
        assert!(text.contains("This code will expire in 10 minutes."));
        assert_eq!(linked_url(text), None);
    }

    fn invitation(message: &str) -> InvitationEmail<'_> {
        InvitationEmail {
            recipient_email: "invitee@example.com",
            recipient_name: "Invitee",
            sender_name: "Admin",
            site_name: "Test Site",
            message,
            url: "https://test-site.wikijump.com/-/invite/token",
        }
    }

    #[tokio::test]
    async fn invitation_email_names_the_site_and_quotes_a_message_if_any() {
        for (message, middle) in [
            (" Welcome! ", "\n\nWelcome!\n\nAccept the invitation\n"),
            (" \n", "join Test Site.\n\nAccept the invitation\n"),
        ] {
            let (sent, _) = Script::default()
                .run(async |ctx| {
                    let locales = [str!("en")];
                    EmailService::send_invitation_email(
                        ctx,
                        invitation(message),
                        &locales,
                    )
                    .await;
                    sent_emails(ctx)
                })
                .await;
            assert_eq!(sent.len(), 1);
            let email = &sent[0].email;
            assert_eq!(email.to_addresses()[0].email(), "invitee@example.com");
            assert_eq!(email.subject_line(), "Invitation to join Test Site");
            let text = email.text_body_content().unwrap();
            assert!(text.starts_with("Hello, Invitee!\n\nAdmin has invited you"));
            assert!(text.contains(middle), "{text}");
            assert_eq!(
                linked_url(text),
                Some("https://test-site.wikijump.com/-/invite/token")
            );
        }
    }

    #[tokio::test]
    async fn account_mail_that_cannot_be_composed_or_delivered_is_dropped() {
        for (script, locale) in [(Script::default(), "!!"), (mailer_down(), "en")] {
            let (sent, _) = script
                .run(async |ctx| {
                    let locales = [str!(locale)];
                    EmailService::send_token_email(
                        ctx,
                        "user@example.com",
                        EmailTokenPurpose::VerifyEmail,
                        &issued_token("secret-token"),
                        &locales,
                    )
                    .await;
                    EmailService::send_invitation_email(ctx, invitation(""), &locales)
                        .await;
                    sent_emails(ctx)
                })
                .await;
            assert!(sent.is_empty(), "{locale}");
        }
    }

    #[tokio::test]
    async fn notification_email_is_rendered_from_its_view() {
        let view = EmailNotificationView {
            lang: str!("en"),
            service_name: str!(DEFAULT_SERVICE_NAME),
            subject: str!("New reply"),
            greeting: str!("Hello"),
            intro: str!("Someone replied."),
            message: None,
            code: None,
            action: None,
            expires: None,
            outro: str!("Bye"),
            unsubscribe: None,
        };
        let ((output, sent), _) = Script::default()
            .run(async |ctx| {
                let output = EmailService::send_notification_email(
                    ctx,
                    EmailSender::Notification,
                    "user@example.com",
                    &view,
                )
                .await;
                (output, sent_emails(ctx))
            })
            .await;
        assert_eq!(output.unwrap().message_id, sent[0].id);
        let email = &sent[0].email;
        assert_eq!(
            email.from_address().unwrap().email(),
            "notifications@wikijump.com"
        );
        assert_eq!(email.to_addresses()[0].email(), "user@example.com");
        assert_eq!(email.subject_line(), "New reply");
        assert_eq!(
            email.text_body_content(),
            Some("Hello\n\nSomeone replied.\n\nBye")
        );
        let html = email.html_body_content().unwrap();
        assert!(html.contains("Someone replied."));
    }

    #[tokio::test]
    async fn mail_form_messages_are_not_delivered() {
        let message = MailFormMessage {
            recipients: str!("staff@example.com"),
            title: str!("Contact"),
            body: str!("Hello"),
        };
        let (sent, _) = Script::default()
            .run(async |ctx| {
                EmailService::send_mail_form_message(&message).await;
                sent_emails(ctx)
            })
            .await;
        assert!(sent.is_empty());
    }

    fn verification() -> Script {
        let unverified = UserModel {
            email_verified_at: None,
            ..sample_user(42)
        };
        Script::default()
            .rows([unverified.clone()])
            .affected(1)
            .rows([unverified])
            .value("event_id", 1i64)
    }

    async fn verify_user_email(ctx: &ServiceContext<'_>) -> Result<()> {
        let ip_address = IpAddr::V4(Ipv4Addr::LOCALHOST);
        EmailService::verify_user_email(ctx, 42, ip_address).await
    }

    #[tokio::test]
    async fn verifying_marks_only_the_given_user() {
        let script = verification().no_rows().no_rows().rows([sample_user(42)]);
        let (verified, sql) = script.run(verify_user_email).await;
        verified.unwrap();
        assert!(sql[6].starts_with(r#"UPDATE "user" SET "#));
        assert!(sql[6].contains(r#""email_verified_at" = '"#));
        assert!(sql[6].contains(r#""user"."user_id" = 42"#));

        script
            .assert_failures_surface(ErrorType::User, verify_user_email)
            .await;
    }

    #[tokio::test]
    async fn address_verified_by_another_user_is_not_verified_again() {
        let script = verification().rows([sample_user(77)]);
        let (verified, sql) = script.run(verify_user_email).await;
        assert_eq!(verified.unwrap_err().error_type, ErrorType::User);
        assert!(!sql.iter().any(|sql| sql.starts_with("UPDATE")));
    }
}
