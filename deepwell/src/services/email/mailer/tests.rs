/*
 * services/email/mailer/tests.rs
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

use super::*;

fn mail(subject: &str) -> Email {
    Email::new()
        .from("noreply@example.com")
        .to("user@example.com")
        .subject(subject)
}

fn kept_subjects(mailer: &EmailMailer) -> Vec<String> {
    mailer
        .local_emails()
        .unwrap()
        .into_iter()
        .map(|stored| stored.email.subject_line().to_owned())
        .collect()
}

#[tokio::test]
async fn local_mailer_keeps_mail_in_sending_order() {
    let mailer = EmailMailer::local();
    assert_eq!(mailer.provider_name(), "local");
    assert!(kept_subjects(&mailer).is_empty());

    let first = mailer.deliver(mail("first")).await.unwrap();
    let second = mailer.deliver(mail("second")).await.unwrap();
    assert_ne!(first.message_id, second.message_id);
    assert_eq!(kept_subjects(&mailer), ["first", "second"]);
}

#[tokio::test]
async fn simulated_failure_rejects_mail_until_it_is_cleared() {
    let mailer = EmailMailer::local();
    mailer.set_local_failure(Some("mail server is down"));
    let error = mailer.deliver(mail("lost")).await.unwrap_err();
    assert!(error.to_string().contains("mail server is down"));
    assert!(kept_subjects(&mailer).is_empty());

    mailer.set_local_failure(None);
    mailer.deliver(mail("delivered")).await.unwrap();
    assert_eq!(kept_subjects(&mailer), ["delivered"]);
}

#[test]
fn debug_output_names_only_the_provider() {
    let debug = format!("{:?}", EmailMailer::local());
    assert_eq!(debug, r#"EmailMailer("local")"#);
}
