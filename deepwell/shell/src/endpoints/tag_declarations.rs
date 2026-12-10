use super::prelude::*;
use deepwell_core::services::tag::{
    TagDeclarationFile, TagDeclarationValidationReport, TagExpansionDirection,
    parse_category_tag_config, parse_tag_declaration_file,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct ParseTagDeclarationsInput {
    pub source: String,
}

#[derive(Debug, Deserialize)]
pub struct ValidateTagDeclarationsInput {
    pub declarations_source: String,
    #[serde(default)]
    pub category_config_source: Option<String>,
    pub page_tags: Vec<String>,
    #[serde(default)]
    pub reject_unknown: bool,
}

#[derive(Debug, Deserialize)]
pub struct ExpandTagQueryInput {
    pub declarations_source: String,
    pub seed_tags: Vec<String>,
    pub direction: TagExpansionDirection,
}

pub async fn tag_declarations_parse(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagDeclarationFile> {
    let input: ParseTagDeclarationsInput = parse!(params);
    parse_tag_declaration_file(&input.source)
        .map_err(|msg| Error::new(msg, ErrorType::Request).into())
}

pub async fn tag_declarations_validate(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<TagDeclarationValidationReport> {
    let input: ValidateTagDeclarationsInput = parse!(params);
    let decl = parse_tag_declaration_file(&input.declarations_source)
        .map_err(|msg| Error::new(msg, ErrorType::Request))?;
    let cfg = match input.category_config_source.as_deref() {
        Some(src) => Some(
            parse_category_tag_config(src)
                .map_err(|msg| Error::new(msg, ErrorType::Request))?,
        ),
        None => None,
    };
    Ok(decl.validate_tags(&input.page_tags, cfg.as_ref(), input.reject_unknown))
}

pub async fn tag_declarations_expand_query(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<String>> {
    let input: ExpandTagQueryInput = parse!(params);
    let decl = parse_tag_declaration_file(&input.declarations_source)
        .map_err(|msg| Error::new(msg, ErrorType::Request))?;
    Ok(decl.expand_tag_query(&input.seed_tags, input.direction))
}

pub async fn tag_declarations_generate_docs(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<String> {
    let input: ParseTagDeclarationsInput = parse!(params);
    let decl = parse_tag_declaration_file(&input.source)
        .map_err(|msg| Error::new(msg, ErrorType::Request))?;
    Ok(decl.generate_documentation())
}
