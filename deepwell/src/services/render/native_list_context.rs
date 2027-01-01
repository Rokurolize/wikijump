mod source_scopes;

pub(super) use source_scopes::{
    collect_module_closes, collect_unproven_scope_ranges,
    collect_unproven_scope_ranges_with_closure, matching_source_scope_close_with_cursors,
};

#[cfg(test)]
mod tests {
    use super::super::literal_regions::LiteralRegionIndex;
    use super::*;

    #[test]
    fn mismatched_scope_closers_stay_within_a_linear_scan_budget() {
        let mut source = String::new();
        for _ in 0..20_000 {
            source.push_str("[[span]]");
        }
        for _ in 0..20_000 {
            source.push_str("[[/bold]]");
        }
        let literals = LiteralRegionIndex::new_wikidot_module_recognition(&source);
        ftml::reset_work();
        ftml::work::observe_input(source.len());
        let ranges = collect_unproven_scope_ranges(&source, &literals);
        assert!(
            ftml::work_within_linear_bound(256, 4096),
            "work {} exceeded linear bound for {} input bytes",
            ftml::work_units(),
            ftml::input_bytes(),
        );
        assert_eq!(ranges, vec![0..source.len()]);
    }
}
