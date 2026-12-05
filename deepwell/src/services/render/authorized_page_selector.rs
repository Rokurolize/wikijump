use std::collections::BTreeMap;

use crate::error::Result;
use crate::models::page::Model as PageModel;
use crate::services::ServiceContext;
use crate::services::page::PageService;
use crate::services::permission::PermissionService;
use crate::services::render::service::RenderService;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::types::Reference;

pub(crate) struct AuthorizedPageSelector<'a, 'ctx> {
    ctx: &'a ServiceContext<'ctx>,
    viewer_user_id: Option<i64>,
    decisions: BTreeMap<(i64, i64, i64), bool>,
    category_permissions: BTreeMap<(i64, Option<i64>), bool>,
}

impl RenderService {
    pub async fn resolve_viewable_page_models(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        site_id: i64,
        references: &[Reference<'_>],
    ) -> Result<Vec<PageModel>> {
        AuthorizedPageSelector::new(ctx, viewer_user_id)
            .resolve_models(site_id, references)
            .await
    }
}

impl<'a, 'ctx> AuthorizedPageSelector<'a, 'ctx> {
    pub(crate) fn new(
        ctx: &'a ServiceContext<'ctx>,
        viewer_user_id: Option<i64>,
    ) -> Self {
        Self {
            ctx,
            viewer_user_id,
            decisions: BTreeMap::new(),
            category_permissions: BTreeMap::new(),
        }
    }

    pub(crate) async fn filter_models(
        &mut self,
        pages: impl IntoIterator<Item = PageModel>,
    ) -> Result<Vec<PageModel>> {
        let mut category_permissions = std::mem::take(&mut self.category_permissions);
        let result = self
            .filter_models_with_category_permissions(pages, &mut category_permissions)
            .await;
        self.category_permissions = category_permissions;
        result
    }

    pub(crate) async fn filter_models_with_category_permissions(
        &mut self,
        pages: impl IntoIterator<Item = PageModel>,
        category_permissions: &mut BTreeMap<(i64, Option<i64>), bool>,
    ) -> Result<Vec<PageModel>> {
        let pages = pages.into_iter().collect::<Vec<_>>();
        let undecided = pages
            .iter()
            .filter(|page| !self.decisions.contains_key(&Self::key(page)))
            .collect::<Vec<_>>();
        let references = undecided
            .iter()
            .map(|page| ViewablePageRef {
                page_id: page.page_id,
                site_id: page.site_id,
                page_category_id: Some(page.page_category_id),
                slug: Some(page.slug.clone()),
            })
            .collect::<Vec<_>>();
        let decisions = view_decisions_for_scanned_pages(
            self.ctx,
            self.viewer_user_id,
            &references,
            category_permissions,
        )
        .await?;
        for (page, decision) in undecided.into_iter().zip(decisions) {
            self.decisions.insert(Self::key(page), decision);
        }
        Ok(pages
            .into_iter()
            .filter(|page| self.decisions[&Self::key(page)])
            .collect())
    }

    fn key(page: &PageModel) -> (i64, i64, i64) {
        (page.site_id, page.page_id, page.page_category_id)
    }

    pub(crate) async fn resolve_models(
        &mut self,
        site_id: i64,
        references: &[Reference<'_>],
    ) -> Result<Vec<PageModel>> {
        let pages = PageService::get_pages(self.ctx, site_id, references).await?;
        self.filter_models(pages).await
    }

    pub(crate) async fn check_page_viewability(
        &mut self,
        page: &PageModel,
    ) -> Result<bool> {
        let key = Self::key(page);
        if let Some(decision) = self.decisions.get(&key) {
            return Ok(*decision);
        }

        let decision = PermissionService::check_user_can_view_page(
            self.ctx,
            self.viewer_user_id,
            page,
        )
        .await?;
        self.decisions.insert(key, decision);
        Ok(decision)
    }
}
