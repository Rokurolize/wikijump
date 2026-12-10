use super::prelude::*;
use crate::constants::ADMIN_USER_ID;
use crate::services::page_edit_metrics::{
    PageEditDeniedAttemptView, PageEditTargetMetric, PageEditTargetMetricsQuery,
};
use crate::services::{MutationAuthorization, PageEditMetricsService, PermissionService};

#[derive(Deserialize, Debug)]
struct ListRecentDeniedAttemptsInput {
    site_id: i64,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    limit: Option<u64>,
}

async fn require_site_admin(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    action: &str,
) -> Result<i64> {
    let actor = MutationAuthorization::require_authenticated(ctx, action)?;
    if actor != ADMIN_USER_ID {
        let allowed =
            PermissionService::check_user_can_access_admin(ctx, Some(actor), site_id)
                .await?;
        if !allowed {
            bail!(Error::new(
                format!("{action} requires site administrator privileges"),
                ErrorType::PermissionDenied,
            ));
        }
    }
    Ok(actor)
}

pub async fn page_edit_denied_metrics_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageEditTargetMetric>> {
    let query: PageEditTargetMetricsQuery = parse!(params, BadRequest);
    let _actor =
        require_site_admin(ctx, query.site_id, "view denied page edit metrics").await?;
    PageEditMetricsService::site_target_metrics(ctx, query).await
}

pub async fn page_edit_denied_attempts_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<PageEditDeniedAttemptView>> {
    let input: ListRecentDeniedAttemptsInput = parse!(params, BadRequest);
    let _actor =
        require_site_admin(ctx, input.site_id, "list denied page edit attempts").await?;
    PageEditMetricsService::list_recent_attempts(
        ctx,
        input.site_id,
        input.slug.as_deref(),
        input.limit,
    )
    .await
}
