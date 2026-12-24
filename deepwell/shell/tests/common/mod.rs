/*
 * tests/common/mod.rs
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

#[macro_use]
mod assert;

#[macro_use]
mod endpoint;

#[macro_use]
mod error;

mod params;
mod runner;

#[allow(unused_imports)]
pub use self::error::extract_error;

#[allow(unused_imports)]
pub use self::params::*;
pub use self::runner::TestRunner;
use deepwell::error::prelude::Result;
use deepwell::services::page_edit_lock::AcquirePageEditLock;
use deepwell::services::user::{
    CreateUser, CreateUserOutput, UpdateUserBody, UserService,
};
use deepwell::services::{PageEditLockService, RequestContext, ServiceContext};
use deepwell::types::{Maybe, PageEditLockMode, Reference, UserType};
use std::net::{IpAddr, Ipv4Addr};

#[allow(dead_code)]
pub async fn acquire_page_edit_lease(
    runner: &TestRunner,
    site_id: i64,
    page: &serde_json::Value,
    user_id: i64,
) -> serde_json::Value {
    let page = match page {
        serde_json::Value::Number(number) => {
            Reference::Id(number.as_i64().expect("page id should be an integer"))
        }
        serde_json::Value::String(slug) => {
            Reference::Slug(std::borrow::Cow::Owned(slug.clone()))
        }
        _ => panic!("page reference should be an id or a slug: {page}"),
    };
    let output = PageEditLockService::acquire(
        runner.context(),
        AcquirePageEditLock {
            site_id,
            page,
            user_id,
            mode: PageEditLockMode::Page,
            section_index: None,
        },
    )
    .await
    .expect("test edit lease acquisition should not error");
    let grant = output
        .grant
        .expect("test edit lease acquisition should grant");
    serde_json::json!({
        "lock_id": grant.lock_id,
        "lock_secret": grant.lock_secret,
        "mode": "page",
    })
}

#[allow(dead_code)]
pub const IP_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 10));

#[allow(dead_code)]
pub async fn allow_registration_without_challenge(runner: &mut TestRunner) {
    runner.set_request_context(RequestContext {
        user_id: Some(deepwell::constants::ADMIN_USER_ID),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        platform_setting_update,
        serde_json::json!({
            "registration_challenge_required": false,
            "ip_address": IP_ADDRESS,
        }),
    );
    runner.set_request_context(RequestContext::default());
}

#[allow(dead_code)]
pub async fn verify_fixture_user_email_in_context(
    ctx: &ServiceContext<'_>,
    user_id: i64,
) -> Result<()> {
    UserService::update(
        ctx,
        Reference::Id(user_id),
        IP_ADDRESS,
        UpdateUserBody {
            email_verified: Maybe::Set(true),
            ..Default::default()
        },
    )
    .await?;
    Ok(())
}

#[allow(dead_code)]
pub async fn verify_fixture_user_email(runner: &TestRunner, user_id: i64) -> Result<()> {
    verify_fixture_user_email_in_context(runner.context(), user_id).await
}

#[allow(dead_code)]
pub fn generate_test_password() -> String {
    cuid2::cuid()
}

#[allow(dead_code)]
pub async fn create_verified_user(
    ctx: &ServiceContext<'_>,
    input: CreateUser,
) -> Result<CreateUserOutput> {
    let user_type = input.user_type;
    let output = UserService::create(ctx, input).await?;
    if user_type == UserType::Regular {
        verify_fixture_user_email_in_context(ctx, output.user_id).await?;
    }
    Ok(output)
}

#[allow(dead_code)]
pub async fn wait_for_fresh_totp_window(
    time_step: u64,
    time_skew: i64,
    min_remaining_secs: u64,
) -> u64 {
    assert!(time_step > 0, "TOTP time step must be nonzero");
    assert!(
        min_remaining_secs <= time_step,
        "minimum remaining TOTP window cannot exceed the time step"
    );
    loop {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_secs()
            .checked_add_signed(time_skew)
            .expect("configured TOTP time offset should produce a valid timestamp");
        let remaining = time_step - (timestamp % time_step);
        if remaining >= min_remaining_secs {
            return timestamp;
        }
        tokio::time::sleep(std::time::Duration::from_millis(
            remaining.saturating_mul(1000).saturating_add(50),
        ))
        .await;
    }
}

#[allow(dead_code)]
pub fn wrong_totp_code(
    totp: &rust_otp::TOTP,
    timestamp: u64,
    time_step: u64,
    digits: u32,
) -> String {
    let modulus = 10_u32.pow(digits);
    let current = totp.generate_at(timestamp);
    let next = totp.generate_at(timestamp.saturating_add(time_step));
    let mut candidate = (current + 1) % modulus;
    if candidate == next {
        candidate = (candidate + 1) % modulus;
    }
    candidate.to_string()
}
