use super::RenderService;

impl RenderService {
    pub(super) fn trim_wikidot_document_leading_whitespace(wikitext: &mut String) {
        let trimmed = wikitext.trim_start_matches([' ', '\t', '\n', '\r']);
        if trimmed.len() == wikitext.len() {
            return;
        }
        *wikitext = trimmed.to_owned();
    }
}
