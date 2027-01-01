pub mod footnote_dom;
pub mod text_fragments;

#[cfg(test)]
mod tests {
    #[test]
    fn compatibility_module_path_is_available_to_coverage() {
        assert!(file!().ends_with("compat/mod.rs"));
    }
}
