import tempfile
import unittest
from pathlib import Path

from scripts import merge_lcov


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
                "TN:\nSF:deepwell/src/a.rs\nDA:1,3\nDA:2,3\nDA:5,0\nLF:3\nLH:2\nend_of_record\n"
                "TN:\nSF:deepwell/src/b.rs\nDA:10,4\nLF:1\nLH:1\nend_of_record\n",
            )

    def test_rejects_empty_and_unclosed_inputs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            empty = root / "empty.lcov"
            empty.write_text("", encoding="utf-8")
            unclosed = root / "unclosed.lcov"
            unclosed.write_text("SF:a.rs\nDA:1,1\n", encoding="utf-8")
            da_before_sf = root / "bad.lcov"
            da_before_sf.write_text("DA:1,1\n", encoding="utf-8")
            for bad in (empty, unclosed, da_before_sf):
                with self.assertRaises(ValueError):
                    merge_lcov.parse_lcov(bad)

    def test_missing_file_returns_nonzero(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rc = merge_lcov.main(
                ["--output", str(root / "out.lcov"), str(root / "missing.lcov")]
            )
            self.assertEqual(rc, 1)


if __name__ == "__main__":
    unittest.main()
