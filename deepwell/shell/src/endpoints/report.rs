use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::report::{
    CreateReport, GetMessageReportFlag, GetReport, GetUserReportFlag, ListReports,
    MessageReportFlagRetractView, MessageReportFlagView, ReportCreateView,
    ReportDetailView, ReportListView, ReportService, ReportView, ResolveReport,
    RetractMessageReportFlag, RetractUserReportFlag, UserReportFlagRetractView,
    UserReportFlagView,
};

pub async fn report_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReportCreateView> {
    let input: CreateReport = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "create a report")?;
    ReportService::create(ctx, input).await
}

pub async fn report_user_flag_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserReportFlagView> {
    let input: GetUserReportFlag = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "get a user report flag")?;
    ReportService::user_flag(ctx, input).await
}

pub async fn report_user_flag_retract(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserReportFlagRetractView> {
    let input: RetractUserReportFlag = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "retract a user report flag")?;
    ReportService::retract_user_flag(ctx, input).await
}

pub async fn report_message_flag_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageReportFlagView> {
    let input: GetMessageReportFlag = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "get a message report flag")?;
    ReportService::message_flag(ctx, input).await
}

pub async fn report_message_flag_retract(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageReportFlagRetractView> {
    let input: RetractMessageReportFlag = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "retract a message report flag")?;
    ReportService::retract_message_flag(ctx, input).await
}

pub async fn report_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReportListView> {
    let input: ListReports = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "list reports")?;
    ReportService::list(ctx, input).await
}

pub async fn report_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReportDetailView> {
    let input: GetReport = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "get a report")?;
    ReportService::get(ctx, input).await
}

pub async fn report_resolve(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReportView> {
    let input: ResolveReport = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "resolve a report")?;
    ReportService::resolve(ctx, input).await
}
