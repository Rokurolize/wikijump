use super::prelude::*;
use crate::services::RegistrationChallengeService;
use crate::services::registration_challenge::{
    IssuedRegistrationChallenge, VerifiedRegistrationChallenge,
};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
struct RegistrationChallengeIssueInput {
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct RegistrationChallengeVerifyInput {
    token: String,
    response: String,
    ip_address: IpAddr,
}

pub async fn registration_challenge_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IssuedRegistrationChallenge> {
    let input: RegistrationChallengeIssueInput = parse!(params, User);
    RegistrationChallengeService::issue(ctx, input.ip_address).await
}

pub async fn registration_challenge_verify(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<VerifiedRegistrationChallenge> {
    let input: RegistrationChallengeVerifyInput = parse!(params, User);
    RegistrationChallengeService::verify(
        ctx,
        &input.token,
        &input.response,
        input.ip_address,
    )
    .await
}
