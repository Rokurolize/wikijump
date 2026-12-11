use super::*;

pub(super) async fn build_page_output(
    ctx: &ServiceContext<'_>,
    page: PageModel,
    details: PageDetails,
    viewer_user_id: Option<i64>,
) -> Result<Option<GetPageOutput>> {
    let make_error = || Error::new("failed to build page output", ErrorType::Page);

    let can_view_source =
        PermissionService::check_user_can_view_page_source(ctx, viewer_user_id, &page)
            .await
            .or_raise(make_error)?;

    let revision = PageRevisionService::get_latest(ctx, page.site_id, page.page_id)
        .await
        .or_raise(make_error)?;

    let category =
        CategoryService::get(ctx, page.site_id, Reference::from(page.page_category_id))
            .await
            .or_raise(make_error)?;

    let (wikitext, compiled_body_html, compiled_body_styles) = join!(
        async {
            if details.wikitext && can_view_source {
                TextService::get(ctx, &revision.wikitext_hash)
                    .await
                    .map(Some)
            } else {
                Ok(None)
            }
        },
        async {
            if details.compiled_html {
                TextService::get(ctx, &revision.compiled_body_html_hash)
                    .await
                    .map(Some)
            } else {
                Ok(None)
            }
        },
        async {
            if details.compiled_html {
                TextService::get_option(ctx, &revision.compiled_body_styles_hash).await
            } else {
                Ok(None)
            }
        },
    );
    let (wikitext, compiled_body_html, compiled_body_styles) =
        raise_multiple!(wikitext, compiled_body_html, compiled_body_styles; make_error);
    let compiled_body_html = if details.compiled_html {
        Some(
            ViewService::viewer_safe_compiled_body(
                ctx,
                page.site_id,
                page.page_id,
                &revision,
                wikitext.as_deref(),
                ctx.request().user_id,
                compiled_body_html.unwrap_or_default(),
            )
            .await
            .or_raise(make_error)?,
        )
    } else {
        None
    };
    let compiled_body_styles = if details.compiled_html {
        Some(
            compiled_body_styles
                .map(|styles| crate::services::render::decode_compiled_styles(&styles))
                .transpose()
                .or_raise(make_error)?
                .unwrap_or_default(),
        )
    } else {
        None
    };

    let (rating, layout) = join!(
        ScoreService::score(ctx, page.page_id),
        SettingsService::get_layout(ctx, page.site_id, Some(page.page_id)),
    );
    let (rating, layout) = raise_multiple!(rating, layout; make_error);

    Ok(Some(GetPageOutput {
        page_id: page.page_id,
        page_created_at: page.created_at,
        page_updated_at: page.updated_at,
        page_deleted_at: page.deleted_at,
        page_revision_count: revision.revision_number + 1,
        site_id: page.site_id,
        page_category_id: category.category_id,
        page_category_slug: category.slug,
        discussion_thread_id: page.discussion_thread_id,
        revision_id: revision.revision_id,
        revision_type: revision.revision_type,
        revision_created_at: revision.created_at,
        revision_number: revision.revision_number,
        revision_user_id: revision.user_id,
        wikitext,
        compiled_body_html,
        compiled_body_styles,
        compiled_at: revision.compiled_at,
        compiled_generator: revision.compiled_generator,
        revision_comments: revision.comments,
        hidden_fields: revision.hidden,
        title: revision.title,
        alt_title: revision.alt_title,
        secondary_title: revision.secondary_title,
        slug: revision.slug,
        tags: revision.tags,
        rating,
        layout,
    }))
}

pub(super) async fn build_page_deleted_output(
    ctx: &ServiceContext<'_>,
    page: PageModel,
) -> Result<Option<GetDeletedPageOutput>> {
    let make_error = || {
        Error::new(
            "failed to build page output for a deleted page",
            ErrorType::Page,
        )
    };

    let revision = PageRevisionService::get_latest(ctx, page.site_id, page.page_id)
        .await
        .or_raise(make_error)?;

    let rating = ScoreService::score(ctx, page.page_id)
        .await
        .or_raise(make_error)?;

    Ok(Some(GetDeletedPageOutput {
        page_id: page.page_id,
        page_created_at: page.created_at,
        page_updated_at: page.updated_at,
        page_deleted_at: page.deleted_at.expect("Page should be deleted"),
        page_revision_count: revision.revision_number,
        site_id: page.site_id,
        discussion_thread_id: page.discussion_thread_id,
        hidden_fields: revision.hidden,
        title: revision.title,
        alt_title: revision.alt_title,
        secondary_title: revision.secondary_title,
        slug: revision.slug,
        tags: revision.tags,
        rating,
    }))
}

pub(super) async fn build_page_file_output(
    ctx: &ServiceContext<'_>,
    file: FileModel,
) -> Result<Option<GetFileOutput>> {
    let make_error = || {
        Error::new(
            "failed to build output for a file on a page",
            ErrorType::Page,
        )
    };

    let revision =
        FileRevisionService::get_latest(ctx, file.site_id, file.page_id, file.file_id)
            .await
            .or_raise(make_error)?;

    Ok(Some(GetFileOutput {
        file_id: file.file_id,
        file_created_at: file.created_at,
        file_updated_at: file.updated_at,
        file_deleted_at: file.deleted_at,
        page_id: file.page_id,
        revision_id: revision.revision_id,
        revision_type: revision.revision_type,
        revision_created_at: revision.created_at,
        revision_number: revision.revision_number,
        revision_user_id: revision.user_id,
        name: file.name,
        description: file.description,
        license: file
            .license
            .as_deref()
            .and_then(|value| crate::types::FileLicense::from_storage(value).ok()),
        license_note: file.license_note,
        data: None,
        mime: revision.mime,
        size: revision.size,
        content_type_label: revision.content_type_label,
        content_type_description: revision.content_type_description,
        s3_hash: Bytes::from(revision.s3_hash),
        revision_comments: revision.comments,
        hidden_fields: revision.hidden,
    }))
}
