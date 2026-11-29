use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::report::{
    CreateReport, GetReport, ListReports, ReportCreateView, ReportDetailView,
    ReportListView, ReportService, ReportView, ResolveReport,
};

pub async fn report_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ReportCreateView> {
    let input: CreateReport = parse!(params, ModerationReview);
    MutationAuthorization::require_authenticated(ctx, "create a report")?;
    ReportService::create(ctx, input).await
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
