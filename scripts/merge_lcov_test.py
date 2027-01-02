import tempfile
import unittest
from pathlib import Path

from scripts import coverage_receipt, merge_lcov


class MergeLcovTest(unittest.TestCase):
    def test_merges_and_sums_da_hits(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            s1 = root / "s1.lcov"
            s2 = root / "s2.lcov"
            out = root / "merged.lcov"
            s1.write_text(
                "TN:\nSF:deepwell/src/a.rs\nDA:1,2\nDA:2,0\nLF:2\nLH:1\nend_of_record\n",
                encoding="utf-8",
            )
            s2.write_text(
                "TN:\nSF:deepwell/src/a.rs\nDA:1,1\nDA:2,3\nDA:5,0\nLF:3\nLH:2\nend_of_record\n"
                "TN:\nSF:deepwell/src/b.rs\nDA:10,4\nLF:1\nLH:1\nend_of_record\n",
                encoding="utf-8",
            )
            rc = merge_lcov.main(["--output", str(out), str(s1), str(s2)])
            self.assertEqual(rc, 0)
            self.assertEqual(
                out.read_text(encoding="utf-8"),
                "TN:\nSF:deepwell/src/a.rs\n"
                "FNF:0\nFNH:0\nDA:1,3\nDA:2,3\nDA:5,0\nBRF:0\nBRH:0\nLF:3\nLH:2\nend_of_record\n"
                "TN:\nSF:deepwell/src/b.rs\nFNF:0\nFNH:0\nDA:10,4\nBRF:0\nBRH:0\nLF:1\nLH:1\nend_of_record\n",
            )

    def test_merges_mixed_function_branch_and_line_records(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            s1 = root / "s1.lcov"
            s2 = root / "s2.lcov"
            out = root / "merged.lcov"
            s1.write_text(
                "TN:\nSF:deepwell/src/rate.rs\n"
                "FN:1,rate_alpha\nFN:10,rate_beta\n"
                "FNDA:3,rate_alpha\nFNDA:0,rate_beta\n"
                "FNF:99\nFNH:99\n"
                "DA:1,3\nDA:2,3\nDA:6,0\nDA:9,0\n"
                "BRDA:2,0,0,-\nBRDA:2,0,1,0\nBRDA:5,1,0,-\nBRDA:5,1,1,-\n"
                "BRF:99\nBRH:99\nLF:4\nLH:2\nend_of_record\n",
                encoding="utf-8",
            )
            s2.write_text(
                "TN:\nSF:deepwell/src/rate.rs\n"
                "FN:1,rate_alpha\nFN:10,rate_beta\n"
                "FNDA:1,rate_alpha\nFNDA:4,rate_beta\n"
                "FNF:0\nFNH:0\n"
                "DA:1,1\nDA:2,0\nDA:6,1\nDA:7,2\n"
                "BRDA:2,0,0,4\nBRDA:2,0,1,0\nBRDA:5,1,0,-\nBRDA:5,1,1,2\n"
                "BRF:0\nBRH:0\nLF:4\nLH:2\nend_of_record\n",
                encoding="utf-8",
            )
            rc = merge_lcov.main(["--output", str(out), str(s1), str(s2)])
            self.assertEqual(rc, 0)
            self.assertEqual(
                out.read_text(encoding="utf-8"),
                "TN:\nSF:deepwell/src/rate.rs\n"
                "FN:1,rate_alpha\nFN:10,rate_beta\n"
                "FNDA:4,rate_alpha\nFNDA:4,rate_beta\n"
                "FNF:2\nFNH:2\n"
                "DA:1,4\nDA:2,3\nDA:6,1\nDA:7,2\nDA:9,0\n"
                "BRDA:2,0,0,4\nBRDA:2,0,1,0\nBRDA:5,1,0,-\nBRDA:5,1,1,2\n"
                "BRF:4\nBRH:2\nLF:5\nLH:4\nend_of_record\n",
            )

    def test_shared_file_merges_functions_and_branches_without_cross_file_leakage(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            s1 = root / "s1.lcov"
            s2 = root / "s2.lcov"
            out = root / "merged.lcov"
            s1.write_text(
                "TN:\nSF:deepwell/src/shared.rs\n"
                "FN:1,shared_fn\nFNDA:2,shared_fn\n"
                "DA:1,2\nDA:4,0\n"
                "BRDA:2,0,0,1\n"
                "end_of_record\n"
                "TN:\nSF:deepwell/src/only_one.rs\n"
                "FN:1,only_fn\nFNDA:5,only_fn\n"
                "DA:1,5\n"
                "end_of_record\n",
                encoding="utf-8",
            )
            s2.write_text(
                "TN:\nSF:deepwell/src/shared.rs\n"
                "FN:1,shared_fn\nFN:8,extra_fn\n"
                "FNDA:3,shared_fn\nFNDA:1,extra_fn\n"
                "DA:1,3\nDA:4,0\nDA:9,0\n"
                "BRDA:2,0,0,-\nBRDA:2,0,1,2\n"
                "end_of_record\n"
                "TN:\nSF:deepwell/src/other.rs\n"
                "FN:1,shared_fn\nFNDA:7,shared_fn\n"
                "DA:1,7\n"
                "BRDA:2,0,0,1\n"
                "end_of_record\n",
                encoding="utf-8",
            )
            rc = merge_lcov.main(["--output", str(out), str(s1), str(s2)])
            self.assertEqual(rc, 0)
            self.assertEqual(
                out.read_text(encoding="utf-8"),
                "TN:\nSF:deepwell/src/only_one.rs\n"
                "FN:1,only_fn\nFNDA:5,only_fn\n"
                "FNF:1\nFNH:1\n"
                "DA:1,5\n"
                "BRF:0\nBRH:0\nLF:1\nLH:1\nend_of_record\n"
                "TN:\nSF:deepwell/src/other.rs\n"
                "FN:1,shared_fn\nFNDA:7,shared_fn\n"
                "FNF:1\nFNH:1\n"
                "DA:1,7\n"
                "BRDA:2,0,0,1\n"
                "BRF:1\nBRH:1\nLF:1\nLH:1\nend_of_record\n"
                "TN:\nSF:deepwell/src/shared.rs\n"
                "FN:8,extra_fn\nFN:1,shared_fn\n"
                "FNDA:1,extra_fn\nFNDA:5,shared_fn\n"
                "FNF:2\nFNH:2\n"
                "DA:1,5\nDA:4,0\nDA:9,0\n"
                "BRDA:2,0,0,1\nBRDA:2,0,1,2\n"
                "BRF:2\nBRH:2\nLF:3\nLH:1\nend_of_record\n",
            )

    def test_merged_output_keeps_receipt_function_and_branch_totals(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shard = root / "s1.lcov"
            out = root / "merged.lcov"
            shard.write_text(
                "SF:src/a.rs\n"
                "FN:1,func_a\nFNDA:2,func_a\n"
                "FNF:1\nFNH:1\n"
                "DA:1,2\nDA:2,0\n"
                "BRDA:2,0,0,1\nBRDA:2,0,1,-\n"
                "BRF:2\nBRH:1\n"
                "LF:2\nLH:1\nend_of_record\n",
                encoding="utf-8",
            )
            self.assertEqual(merge_lcov.main(["--output", str(out), str(shard)]), 0)
            totals, mapped = coverage_receipt.parse_lcov(out.read_text(encoding="utf-8"))
            self.assertEqual(totals["methods"], 1)
            self.assertEqual(totals["branches"], 2)
            self.assertEqual(mapped, ["src/a.rs"])

    def test_rejects_empty_and_unclosed_inputs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            empty = root / "empty.lcov"
            empty.write_text("", encoding="utf-8")
            unclosed = root / "unclosed.lcov"
            unclosed.write_text("SF:a.rs\nDA:1,1\n", encoding="utf-8")
            da_before_sf = root / "bad.lcov"
            da_before_sf.write_text("DA:1,1\n", encoding="utf-8")
            reopened = root / "reopened.lcov"
            reopened.write_text("SF:a.rs\nSF:b.rs\nend_of_record\n", encoding="utf-8")
            stray_end = root / "stray.lcov"
            stray_end.write_text("end_of_record\n", encoding="utf-8")
            for bad in (empty, unclosed, da_before_sf, reopened, stray_end):
                with self.assertRaises(ValueError):
                    merge_lcov.parse_lcov(bad)

    def test_rejects_malformed_and_conflicting_function_and_branch_records(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cases = {
                "fnda_before_sf.lcov": "FNDA:1,fn\n",
                "fn_no_comma.lcov": "SF:a.rs\nFN:1\nend_of_record\n",
                "fn_bad_line.lcov": "SF:a.rs\nFN:x,fn\nend_of_record\n",
                "fnda_bad_count.lcov": "SF:a.rs\nFNDA:x,fn\nend_of_record\n",
                "brda_short.lcov": "SF:a.rs\nBRDA:1,0,0\nend_of_record\n",
                "brda_bad_taken.lcov": "SF:a.rs\nBRDA:1,0,0,x\nend_of_record\n",
                "fn_conflict.lcov": "SF:a.rs\nFN:1,fn\nFN:2,fn\nend_of_record\n",
            }
            for name, text in cases.items():
                bad = root / name
                bad.write_text(text, encoding="utf-8")
                with self.assertRaises(ValueError):
                    merge_lcov.parse_lcov(bad)
            s1 = root / "conflict1.lcov"
            s2 = root / "conflict2.lcov"
            s1.write_text("SF:a.rs\nFN:1,fn\nend_of_record\n", encoding="utf-8")
            s2.write_text("SF:a.rs\nFN:2,fn\nend_of_record\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                merge_lcov.merge_lcov_files([s1, s2])

    def test_missing_file_returns_nonzero(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rc = merge_lcov.main(
                ["--output", str(root / "out.lcov"), str(root / "missing.lcov")]
            )
            self.assertEqual(rc, 1)


if __name__ == "__main__":
    unittest.main()
