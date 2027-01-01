/*
 * services/email/template.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use askama::Template;
use mrml::prelude::render::RenderOptions;

pub const DEFAULT_SERVICE_NAME: &str = "Wikijump";

/// Primary call-to-action button and fallback URL shown in an email notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailAction {
    pub label: String,
    pub url: String,
    pub copy_hint: Option<String>,
}

/// Optional localized subscription/unsubscribe footer for notification emails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailUnsubscribe {
    pub notice: String,
    pub label: String,
    pub text: String,
    pub url: String,
}

/// Generic view model for rendering both plaintext and MJML-compiled HTML emails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailNotificationView {
    pub lang: String,
    pub service_name: String,
    pub subject: String,
    pub greeting: String,
    pub intro: String,
    pub message: Option<String>,
    pub code: Option<String>,
    pub action: Option<EmailAction>,
    pub expires: Option<String>,
    pub outro: String,
    pub unsubscribe: Option<EmailUnsubscribe>,
}

/// Rendered subject, plaintext body, and MJML-compiled HTML body ready for delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedEmail {
    pub subject: String,
    pub text_body: String,
    pub html_body: String,
}

#[derive(Template, Debug)]
#[template(path = "notification.mjml", escape = "html")]
struct NotificationMjmlTemplate<'a> {
    lang: &'a str,
    service_name: &'a str,
    subject: &'a str,
    greeting: &'a str,
    intro: &'a str,
    message: Option<&'a str>,
    code: Option<&'a str>,
    action: Option<&'a EmailAction>,
    expires: Option<&'a str>,
    outro: &'a str,
    unsubscribe: Option<&'a EmailUnsubscribe>,
}

/// Compiles an MJML document into responsive email HTML using MRML.
pub fn render_mjml(mjml: &str) -> Result<String> {
    let parsed = mrml::parse(mjml).or_raise(|| {
        Error::new("failed to parse MJML email template", ErrorType::Email)
    })?;
    let options = RenderOptions::default();
    parsed
        .element
        .render(&options)
        .or_raise(|| Error::new("failed to render MJML email template", ErrorType::Email))
}

impl EmailNotificationView {
    pub fn render_text(&self) -> String {
        let mut body = String::new();
        body.push_str(&self.greeting);
        body.push_str("\n\n");
        body.push_str(&self.intro);
        body.push_str("\n\n");

        if let Some(message) = self.message.as_deref().map(str::trim)
            && !message.is_empty()
        {
            body.push_str(message);
            body.push_str("\n\n");
        }

        if let Some(code) = self.code.as_deref().map(str::trim)
            && !code.is_empty()
        {
            body.push_str(code);
            body.push_str("\n\n");
        }

        if let Some(action) = &self.action {
            body.push_str(&action.label);
            body.push('\n');
            body.push_str(&action.url);
            body.push_str("\n\n");
        }

        if let Some(expires) = self.expires.as_deref().map(str::trim)
            && !expires.is_empty()
        {
            body.push_str(expires);
            body.push_str("\n\n");
        }

        body.push_str(&self.outro);

        if let Some(unsubscribe) = &self.unsubscribe {
            body.push_str("\n\n---\n");
            body.push_str(&unsubscribe.notice);
            body.push('\n');
            body.push_str(&unsubscribe.text);
            body.push('\n');
            body.push_str(&unsubscribe.label);
            body.push_str(": ");
            body.push_str(&unsubscribe.url);
        }

        body
    }

    pub fn render_mjml(&self) -> Result<String> {
        let template = NotificationMjmlTemplate {
            lang: if self.lang.trim().is_empty() {
                "en"
            } else {
                self.lang.trim()
            },
            service_name: if self.service_name.trim().is_empty() {
                DEFAULT_SERVICE_NAME
            } else {
                self.service_name.trim()
            },
            subject: &self.subject,
            greeting: &self.greeting,
            intro: &self.intro,
            message: self
                .message
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty()),
            code: self
                .code
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty()),
            action: self.action.as_ref(),
            expires: self
                .expires
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty()),
            outro: &self.outro,
            unsubscribe: self.unsubscribe.as_ref(),
        };

        template.render().or_raise(|| {
            Error::new(
                "failed to populate MJML notification template",
                ErrorType::Email,
            )
        })
    }

    pub fn render_html(&self) -> Result<String> {
        let mjml = self.render_mjml()?;
        render_mjml(&mjml)
    }

    pub fn render(&self) -> Result<RenderedEmail> {
        let text_body = self.render_text();
        let html_body = self.render_html()?;
        Ok(RenderedEmail {
            subject: self.subject.clone(),
            text_body,
            html_body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_view() -> EmailNotificationView {
        EmailNotificationView {
            lang: str!("en"),
            service_name: str!(DEFAULT_SERVICE_NAME),
            subject: str!("Verify Email Address"),
            greeting: str!("Verify your email address"),
            intro: str!("Please verify your email address by clicking the button below."),
            message: None,
            code: None,
            action: Some(EmailAction {
                label: str!("Verify Email Address"),
                url: str!("https://wikijump.com/-/verify-email/abc123"),
                copy_hint: Some(str!(
                    "If you are having trouble clicking the 'Verify Email Address' button, copy and paste the following URL into your browser:"
                )),
            }),
            expires: None,
            outro: str!(
                "If you did not create an account, no further action is required."
            ),
            unsubscribe: None,
        }
    }

    #[test]
    fn generic_notification_renders_both_plaintext_and_mjml_html() {
        let rendered = sample_view().render().expect("template should render");

        assert_eq!(rendered.subject, "Verify Email Address");
        assert!(rendered.text_body.contains("Verify your email address"));
        assert!(
            rendered
                .text_body
                .contains("https://wikijump.com/-/verify-email/abc123")
        );

        assert!(rendered.html_body.contains("<!doctype html>"));
        assert!(rendered.html_body.contains("lang=\"en\""));
        assert!(rendered.html_body.contains("Verify your email address"));
        assert!(
            rendered
                .html_body
                .contains("href=\"https://wikijump.com/-/verify-email/abc123\"")
        );
        assert!(
            rendered
                .html_body
                .contains("If you are having trouble clicking")
        );
    }

    #[test]
    fn notification_template_escapes_untrusted_html() {
        let mut view = sample_view();
        view.message = Some(str!("<script>alert('xss')</script> & \"quotes\""));
        view.action = None;

        let rendered = view.render().expect("escaped template should render");

        assert!(!rendered.html_body.contains("<script>"));
        assert!(rendered.html_body.contains("&#60;script&#62;"));
        assert!(rendered.html_body.contains("&#60;/script&#62; &#38; "));
    }

    #[test]
    fn notification_template_renders_localized_one_time_code_and_unsubscribe() {
        let view = EmailNotificationView {
            lang: str!("ja"),
            service_name: str!("Wikijump"),
            subject: str!("ワンタイム認証コード"),
            greeting: str!("ワンタイム認証コード"),
            intro: str!("以下のワンタイムコードを入力してください。"),
            message: None,
            code: Some(str!("482910")),
            action: None,
            expires: Some(str!("このコードは10分後に期限切れになります。")),
            outro: str!("このコードをリクエストしていない場合は無視してください。"),
            unsubscribe: Some(EmailUnsubscribe {
                notice: str!(
                    "このメールは、Wikijumpを購読しているため送信されています。"
                ),
                label: str!("購読解除"),
                text: str!("購読を解除するには、以下のリンクをクリックしてください。"),
                url: str!("https://wikijump.com/-/unsubscribe/token"),
            }),
        };

        let rendered = view.render().expect("Japanese MJML template should render");

        assert!(rendered.text_body.contains("482910"));
        assert!(
            rendered
                .text_body
                .contains("購読解除: https://wikijump.com/-/unsubscribe/token")
        );
        assert!(rendered.html_body.contains("lang=\"ja\""));
        assert!(rendered.html_body.contains("482910"));
        assert!(
            rendered
                .html_body
                .contains("このコードは10分後に期限切れになります。")
        );
        assert!(
            rendered
                .html_body
                .contains("href=\"https://wikijump.com/-/unsubscribe/token\"")
        );
    }

    #[test]
    fn invalid_mjml_returns_email_error() {
        let error = render_mjml("<mjml><mj-body><unclosed>")
            .expect_err("malformed MJML should fail");
        assert_eq!(error.error_type, ErrorType::Email);
    }

    #[test]
    fn mjml_that_parses_but_cannot_be_rendered_is_an_email_error() {
        let error = render_mjml(
            "<mjml><mj-body><mj-section><mj-column><mj-carousel><!-- no image -->\
             </mj-carousel></mj-column></mj-section></mj-body></mjml>",
        )
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::Email);
        assert_eq!(error.message, "failed to render MJML email template");
    }

    #[test]
    fn blank_language_and_service_name_fall_back_to_defaults() {
        let mut view = sample_view();
        view.lang = str!(" ");
        view.service_name = str!("\t");
        let mjml = view.render_mjml().unwrap();
        assert!(mjml.starts_with(r#"<mjml lang="en">"#));
        assert!(mjml.contains(&format!("\n          {DEFAULT_SERVICE_NAME}\n")));

        view.lang = str!(" ja ");
        view.service_name = str!(" SCP-JP ");
        let mjml = view.render_mjml().unwrap();
        assert!(mjml.starts_with(r#"<mjml lang="ja">"#));
        assert!(mjml.contains("\n          SCP-JP\n"));
        assert!(!mjml.contains(&format!("\n          {DEFAULT_SERVICE_NAME}\n")));
    }
}
