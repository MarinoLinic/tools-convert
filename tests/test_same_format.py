"""Tests for exact same-format output and advanced writer settings."""

import hashlib
from pathlib import Path
import tempfile
import unittest

from file_convert.cli import list_formats
from file_convert.core import Input, Options, Request, execute, plan, scan_inputs
from file_convert.formats import Engines


class SameFormatTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.engines = Engines()

    def convert(self, *requests):
        items = list(plan(requests, self.engines, self.root / "output"))
        return execute(items, self.engines)

    def test_same_format_folder_with_unknown_extensionless_and_source_files(self):
        originals = {"archive.Unlisted": b"\x99\0", "README": b"",
                     "settings.TS": b"export const foo = 5\r\n", ".editorconfig": b"root = true\n",
                     "anim.apng": b"test fixture for profile-specific suffix"}
        for name, content in originals.items():
            (self.root / name).write_bytes(content)
        inputs = scan_inputs([self.root], include_all=True)
        reports = self.convert(*(Request(item, "same") for item in inputs))
        self.assertEqual(len(reports), len(originals))
        for report in reports:
            self.assertEqual(report["status"], "converted")
            self.assertEqual(report["engine"], "copy")
            output = Path(report["output"])
            self.assertEqual(output.read_bytes(), originals[output.name])
        self.assertEqual(list_formats(self.engines, ".unlisted", "")[0]["engine"], "copy")

    def test_copy_rejects_cross_format_nonmatching_paths_and_options(self):
        source = self.root / "invalid.mp4"
        source.write_bytes(b"not decodable")
        exact, replacement, mislabeled, conflict, unsafe = self.convert(
            Request(Input.file(source), "mp4", Options(copy=True)),
            Request(Input.file(source), "same", Options(copy=True), output=source),
            Request(Input.file(source), "mov", Options(copy=True)),
            Request(Input.file(source), "same", Options(copy=True, width=100)),
            Request(Input.file(source), "bad/extension", from_format="bad/extension"),
        )
        self.assertEqual(exact["status"], "converted")
        self.assertEqual(Path(exact["output"]).read_bytes(), source.read_bytes())
        self.assertTrue(all(item["status"] == "blocked" for item in (replacement, mislabeled, conflict, unsafe)))
        self.assertIn("replace a batch input", replacement["error"])
        self.assertIn("cannot be combined", conflict["error"])

    def test_same_pdf_and_page_selection(self):
        from reportlab.pdfgen.canvas import Canvas
        import pypdfium2

        source = self.root / "report.pdf"
        canvas = Canvas(str(source))
        for page in range(1, 5):
            canvas.drawString(72, 700, f"Page {page}")
            canvas.showPage()
        canvas.save()
        untouched = hashlib.sha256(source.read_bytes()).digest()
        copy, extract, invalid = self.convert(
            Request(Input.file(source), "pdf"),
            Request(Input.file(source), "same", Options(pdf_pages="2,4", pdf_version="1.5")),
            Request(Input.file(source), "pdf", Options(pdf_pages="6")),
        )
        self.assertEqual(copy["engine"], "copy")
        self.assertEqual(hashlib.sha256(Path(copy["output"]).read_bytes()).digest(), untouched)
        self.assertEqual(extract["output_pages"], 2)
        self.assertTrue(Path(extract["output"]).read_bytes().startswith(b"%PDF-1.5"))
        with pypdfium2.PdfDocument(extract["output"]) as document:
            self.assertEqual([page.get_textpage().get_text_bounded().strip() for page in document],
                             ["Page 2", "Page 4"])
        self.assertEqual(invalid["status"], "failed")

    def test_workbook_defaults_keep_formulas_and_custom_sheet_names_work(self):
        from openpyxl import Workbook, load_workbook

        book = Workbook()
        book.active.title = "Original"
        book.active.append(["Name", "Value"])
        book.active.append(["Gate", "=2+3"])
        book.create_sheet("Notes")
        source = self.root / "sheets.xlsx"
        book.save(source)
        exact, custom = self.convert(
            Request(Input.file(source), "same"),
            Request(Input.file(source), "xlsx", Options(sheet="Original", sheet_name="Export")),
        )
        self.assertEqual(exact["engine"], "copy")
        self.assertEqual(Path(exact["output"]).read_bytes(), source.read_bytes())
        with Path(custom["output"]).open("rb") as handle:
            result = load_workbook(handle)
            self.assertEqual(result.sheetnames, ["Export"])
            self.assertEqual(result.active["A2"].value, "Gate")
            result.close()

    def test_source_text_same_format_supports_line_endings(self):
        source = self.root / "script.py"
        source.write_bytes(b"print('fixture')\r\n")
        exact, changed = self.convert(
            Request(Input.file(source), "same"),
            Request(Input.file(source), "same", Options(line_ending="lf", output_encoding="utf-8")),
        )
        self.assertEqual(Path(exact["output"]).read_bytes(), source.read_bytes())
        self.assertEqual(Path(changed["output"]).read_bytes(), b"print('fixture')\n")

    def test_csv_delimiter_encoding_and_line_endings(self):
        source = self.root / "spreadsheet.csv"
        source.write_text("Name;Value\nCafé;3\n", encoding="utf-8")
        report, = self.convert(Request(Input.file(source), "csv", Options(
            input_delimiter="semicolon", delimiter="tab", output_encoding="windows-1252", line_ending="lf"
        )))
        self.assertEqual(Path(report["output"]).read_bytes(), b"Name\tValue\nCaf\xe9\t3\n")
