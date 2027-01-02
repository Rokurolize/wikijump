import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

from scripts import strip_cobertura_closing_delimiters as mod


class StripCoberturaClosingDelimitersTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, rel, text):
        path = self.dir / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def test_strips_non_empty_delimiters_and_preserves_empty_comment_trivia(self):
        self.write(
            "src/demo.rs",
            "fn demo(flag: bool) {\n"
            "    if flag {\n"
            "        work();\n"
            "    }\n"
            "    if flag { // note\n"
            "    }\n"
            "    if flag {\n"
            "        /* outer\n"
            "           /* nested */\n"
            "           end */\n"
            "    }\n"
            "    if flag {\n"
            '        let url = "http://example.com"; // note\n'
            "    }\n"
            "    call(\n"
            "        arg,\n"
            "    );\n"
            "}\n",
        )
        self.write("src/other.ts", "export function f() {\n  return 1\n}\n")
        xml_path = self.write(
            "cobertura.xml",
            '<?xml version="1.0" ?>\n'
            '<coverage branch-rate="0" branches-covered="0" branches-valid="0" lines-covered="0" lines-valid="0" line-rate="0">\n'
            f"  <sources><source>{self.dir.resolve().as_posix()}</source></sources>\n"
            "  <packages>\n"
            '    <package name="pkg" line-rate="0" branch-rate="0">\n'
            "      <classes>\n"
            '        <class name="demo" filename="src/demo.rs" line-rate="0" branch-rate="0">\n'
            "          <methods/>\n"
            "          <lines>\n"
            '            <line number="2" hits="1" branch="false"/>\n'
            '            <line number="3" hits="1" branch="false"/>\n'
            '            <line number="4" hits="0" branch="false"/>\n'
            '            <line number="6" hits="0" branch="false"/>\n'
            '            <line number="11" hits="0" branch="false"/>\n'
            '            <line number="13" hits="1" branch="false"/>\n'
            '            <line number="14" hits="0" branch="false"/>\n'
            '            <line number="16" hits="1" branch="true" condition-coverage="50% (1/2)"/>\n'
            '            <line number="17" hits="0" branch="false"/>\n'
            '            <line number="18" hits="1" branch="false"/>\n'
            "          </lines>\n"
            "        </class>\n"
            '        <class name="other" filename="src/other.ts" line-rate="0" branch-rate="0">\n'
            "          <methods/>\n"
            "          <lines>\n"
            '            <line number="3" hits="0" branch="false"/>\n'
            "          </lines>\n"
            "        </class>\n"
            "      </classes>\n"
            "    </package>\n"
            "  </packages>\n"
            "</coverage>\n",
        )
        rc = mod.main(["--repo-root", str(self.dir), str(xml_path)])
        self.assertEqual(rc, 0)
        root = ET.parse(xml_path).getroot()
        demo_lines = [
            int(el.get("number"))
            for el in root.findall('.//class[@filename="src/demo.rs"]/lines/line')
        ]
        self.assertEqual(demo_lines, [2, 3, 6, 11, 13, 16])
        other_lines = [
            int(el.get("number"))
            for el in root.findall('.//class[@filename="src/other.ts"]/lines/line')
        ]
        self.assertEqual(other_lines, [3])
        self.assertEqual(root.get("lines-valid"), "7")
        self.assertEqual(root.get("lines-covered"), "4")
        self.assertEqual(root.get("branches-valid"), "2")
        self.assertEqual(root.get("branches-covered"), "1")

    def test_rejects_unexpected_root_element(self):
        bad = self.write("bad.xml", "<report/>")
        self.assertEqual(mod.main([str(bad)]), 1)

    def test_workflow_invokes_stripper_after_all_rust_llvm_cov_runs(self):
        wf = (Path(__file__).resolve().parents[1] / ".github/workflows/codecov.yml").read_text(encoding="utf-8")
        self.assertEqual(wf.count("scripts/strip_cobertura_closing_delimiters.py"), 6)


if __name__ == "__main__":
    unittest.main()
