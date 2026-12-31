use super::structs::{CreateSiteAliasInput, SiteAliasResolution};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::{self, Entity as Site};
use crate::models::site_alias::{self, Entity as SiteAlias, Model as SiteAliasModel};
use crate::services::ServiceContext;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, JoinType, QueryFilter, QueryOrder,
    QuerySelect, RelationTrait, Set,
};

const MAX_SITE_ALIAS_SLUG_LEN: usize = 63;

/// Normalizes a wiki alias slug by trimming whitespace and lowercasing ASCII.
pub fn normalize_site_alias_slug(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Validates a normalized wiki alias slug (DNS-label compatible: 1..=63
/// lowercase ASCII alphanumeric or hyphen characters, no leading/trailing
/// hyphen).
pub fn validate_site_alias_slug(raw: &str) -> Result<String> {
    let slug = normalize_site_alias_slug(raw);
    if slug.is_empty() || slug.len() > MAX_SITE_ALIAS_SLUG_LEN {
        return Err(Error::new(
            "site alias slug must be between 1 and 63 characters",
            ErrorType::Site,
        )
        .into());
    }
    if slug.starts_with('-') || slug.ends_with('-') {
        return Err(Error::new(
            "site alias slug cannot start or end with a hyphen",
            ErrorType::Site,
        )
        .into());
    }
    if !slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(Error::new(
            "site alias slug may only contain lowercase letters, digits, and hyphens",
            ErrorType::Site,
        )
        .into());
    }
    Ok(slug)
}

#[derive(Debug)]
pub struct SiteAliasService;

impl SiteAliasService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateSiteAliasInput,
    ) -> Result<SiteAliasModel> {
        let alias_slug = validate_site_alias_slug(&input.alias_slug)?;
        let txn = ctx.transaction();

        let target_site = Site::find_by_id(input.target_site_id)
            .one(txn)
            .await
            .or_raise(|| Error::new("failed to load target site", ErrorType::Site))?
            .ok_or_else(|| {
                Error::new(
                    format!("target site {} not found", input.target_site_id),
                    ErrorType::SiteNotFound,
                )
            })?;

        if target_site.slug.eq_ignore_ascii_case(&alias_slug) {
            return Err(Error::new(
                "site alias slug cannot match the target site's own slug",
                ErrorType::Site,
            )
            .into());
        }

        let colliding_site = Site::find()
            .filter(site::Column::Slug.eq(&alias_slug))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to check site slug collision", ErrorType::Site)
            })?;
        if colliding_site.is_some() {
            return Err(Error::new(
                format!("alias slug '{alias_slug}' is already used by an existing site"),
                ErrorType::Site,
            )
            .into());
        }

        let existing_alias = SiteAlias::find()
            .filter(site_alias::Column::AliasSlug.eq(&alias_slug))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to check existing site alias", ErrorType::Site)
            })?;
        if existing_alias.is_some() {
            return Err(Error::new(
                format!("site alias '{alias_slug}' already exists"),
                ErrorType::Site,
            )
            .into());
        }

        let model = site_alias::ActiveModel {
            alias_slug: Set(alias_slug),
            target_site_id: Set(input.target_site_id),
            created_by_id: Set(input.created_by_id),
            note: Set(input.note),
            ..Default::default()
        };

        model
            .insert(txn)
            .await
            .or_raise(|| Error::new("failed to insert site alias", ErrorType::Site))
    }

    pub async fn delete(ctx: &ServiceContext<'_>, site_alias_id: i64) -> Result<()> {
        let txn = ctx.transaction();
        let result = SiteAlias::delete_by_id(site_alias_id)
            .exec(txn)
            .await
            .or_raise(|| Error::new("failed to delete site alias", ErrorType::Site))?;
        if result.rows_affected == 0 {
            return Err(Error::new(
                format!("site alias {site_alias_id} not found"),
                ErrorType::SiteNotFound,
            )
            .into());
        }
        Ok(())
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        target_site_id: Option<i64>,
    ) -> Result<Vec<SiteAliasModel>> {
        let txn = ctx.transaction();
        let mut query = SiteAlias::find().order_by_asc(site_alias::Column::AliasSlug);
        if let Some(site_id) = target_site_id {
            query = query.filter(site_alias::Column::TargetSiteId.eq(site_id));
        }
        query
            .all(txn)
            .await
            .or_raise(|| Error::new("failed to list site aliases", ErrorType::Site))
    }

    pub async fn resolve(
        ctx: &ServiceContext<'_>,
        raw_alias_slug: &str,
    ) -> Result<Option<SiteAliasResolution>> {
        let alias_slug = normalize_site_alias_slug(raw_alias_slug);
        if alias_slug.is_empty() {
            return Ok(None);
        }
        let Some((alias, Some(target))) = SiteAlias::find()
            .filter(site_alias::Column::AliasSlug.eq(&alias_slug))
            .join(JoinType::InnerJoin, site_alias::Relation::Site.def())
            .select_also(Site)
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to resolve site alias", ErrorType::Site))?
        else {
            return Ok(None);
        };

        Ok(Some(SiteAliasResolution {
            site_alias_id: alias.site_alias_id,
            alias_slug: alias.alias_slug,
            target_site_id: target.site_id,
            target_site_slug: target.slug.clone(),
            target_site_name: target.name,
            redirect_path: format!("/{}", target.slug),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::state_with_database;
    use crate::services::render::wikidot_site;
    use sea_orm::{DatabaseBackend, DbErr, MockDatabase, TransactionTrait};
    use time::OffsetDateTime;

    #[test]
    fn validates_and_normalizes_alias_slugs() {
        assert_eq!(
            validate_site_alias_slug(" 05Command ").expect("valid alias"),
            "05command"
        );
        assert_eq!(
            validate_site_alias_slug("scp-wiki-old").expect("valid hyphenated alias"),
            "scp-wiki-old"
        );
        assert!(validate_site_alias_slug("").is_err());
        assert!(validate_site_alias_slug("-leading").is_err());
        assert!(validate_site_alias_slug("trailing-").is_err());
        assert!(validate_site_alias_slug("bad_underscore").is_err());
        assert!(validate_site_alias_slug("bad/slash").is_err());
        assert!(validate_site_alias_slug(&"a".repeat(64)).is_err());
    }

    #[tokio::test]
    async fn aliases_are_resolved_with_one_query() {
        let alias = site_alias::Model {
            site_alias_id: 3,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            alias_slug: "old".to_owned(),
            target_site_id: 1,
            created_by_id: None,
            note: None,
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[(alias, wikidot_site("target", None))]])
            .append_query_results([Vec::<site_alias::Model>::new()])
            .append_query_errors([DbErr::Custom("alias query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let resolved = SiteAliasService::resolve(&ctx, " OLD ")
            .await
            .unwrap()
            .expect("the alias should resolve");
        assert_eq!(resolved.site_alias_id, 3);
        assert_eq!(resolved.target_site_slug, "target");
        assert_eq!(resolved.redirect_path, "/target");
        for slug in ["unknown", " "] {
            let resolved = SiteAliasService::resolve(&ctx, slug).await.unwrap();
            assert!(resolved.is_none());
        }
        let error = SiteAliasService::resolve(&ctx, "old")
            .await
            .expect_err("a failed alias query should be reported");
        assert_eq!(error.error_type, ErrorType::Site);
    }
}
