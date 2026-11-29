"""Regression coverage for batch safety and file contents."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import tempfile
import unittest

from file_convert.cli import list_formats, read_manifest
from file_convert.core import Input, Options, Request, execute, plan, publish, scan_inputs
from file_convert.formats import Engines


class BatchContract(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.engines = Engines()

    def file(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def plan(self, *requests):
        return list(plan(requests, self.engines, self.root / "output"))

    def test_partial_execution_preserves_inputs(self):
        path = self.file("Ždral.csv", 'name,note\nŽdral,"south, near dock"\n')
        original = path.read_bytes()
        results = execute(self.plan(Request(Input.file(path), "json"), Request(Input.file(path), ".mp4")),
                          self.engines)
        self.assertEqual([item["status"] for item in results], ["converted", "blocked"])
        converted = json.loads(Path(results[0]["output"]).read_text(encoding="utf-8"))
        self.assertEqual(converted, [{"name": "Ždral", "note": "south, near dock"}])
        self.assertEqual(path.read_bytes(), original)

    def test_no_clobber_even_for_concurrent_writers(self):
        destination = self.root / "same.txt"
        left, right = (self.file(name, name) for name in ("A", "B"))

        def attempt(path):
            try:
                publish(path, destination)
                return True
            except FileExistsError:
                return False

        with ThreadPoolExecutor(max_workers=2) as pool:
            self.assertEqual(sorted(pool.map(attempt, (left, right))), [False, True])
        self.assertIn(destination.read_text(encoding="utf-8"), ["A", "B"])

    def test_suffixes_protect_existing_outputs_and_duplicate_names(self):
        files = [self.file(f"{folder}/same.csv", "x\n1\n") for folder in ("a", "b")]
        prior = self.file("output/same.json", "prior")
        inputs = [Request(Input.file(path), "json") for path in files]
        items = self.plan(*inputs)
        self.assertEqual([item.output.name for item in items], ["same (2).json", "same (3).json"])
        self.assertEqual(prior.read_text(encoding="utf-8"), "prior")
        self.assertFalse(items[0].output.exists())

    def test_failed_data_leaves_no_partial_output(self):
        path = self.file("broken.jsonl", '{"a":1}\n{"a":2,"a":3}\n')
        item = self.plan(Request(Input.file(path), "xlsx"))[0]
        result = execute([item], self.engines)[0]
        self.assertEqual(result["status"], "failed")
        self.assertIn("Duplicate key", result["error"])
        self.assertFalse(item.output.exists())
        self.assertFalse(list(item.output.parent.glob(".file-convert-*")))

    def test_workbook_selection_and_formula_like_text(self):
        from openpyxl import Workbook, load_workbook

        workbook = Workbook()
        workbook.active.append(["name"])
        workbook.active.append(["first"])
        second = workbook.create_sheet("Data")
        second.append(["name"])
        second.append(["second"])
        source = self.root / "test.xlsx"
        workbook.save(source)
        requests = [Request(Input.file(source), "csv"),
                    Request(Input.file(source), "csv", Options(sheet="Data")),
                    Request(Input.file(self.file("sample.csv", "name\n=1+2\n")), "xlsx")]
        results = execute(self.plan(*requests), self.engines)
        self.assertEqual([item["status"] for item in results], ["failed", "converted", "converted"])
        self.assertIn("worksheet", results[0]["error"])
        self.assertIn("second", Path(results[1]["output"]).read_text(encoding="utf-8"))
        book = load_workbook(results[2]["output"])
        self.assertEqual((book.active["A2"].value, book.active["A2"].data_type), ("=1+2", "s"))
        book.close()

    def test_image_alpha_and_page_selection(self):
        from PIL import Image

        path = self.root / "layers.tiff"
        with Image.new("RGBA", (32, 32), "#ff000000") as first, Image.new("RGBA", (32, 32), "blue") as second:
            first.save(path, save_all=True, append_images=[second])
        requests = [Request(Input.file(path), "jpg"), Request(Input.file(path), "png", Options(page=2)),
                    Request(Input.file(path), "webp", Options(page=3))]
        reports = execute(self.plan(*requests), self.engines)
        self.assertEqual([item["status"] for item in reports], ["converted", "converted", "failed"])
        with Image.open(reports[0]["output"]) as first, Image.open(reports[1]["output"]) as second:
            self.assertEqual(first.getpixel((0, 0)), (255, 255, 255))
            self.assertEqual(second.getpixel((0, 0)), (0, 0, 255, 255))

    def test_format_lookup_and_manifest_relative_paths(self):
        self.file("test.ts", 'export const value = "<literal>";\n')
        manifest = self.file("batch.json", '{"version":1,"items":[{"input":"test.ts","to":"html","output":"x.html"}]}')
        request = list(read_manifest(manifest, Options()))[0]
        item = self.plan(request)[0]
        self.assertEqual(item.source_format, "ts-code")
        self.assertEqual(item.output, self.root / "x.html")
        self.assertEqual(execute([item], self.engines)[0]["status"], "converted")
        self.assertIn("&lt;literal&gt;", item.output.read_text(encoding="utf-8"))
        self.assertEqual([row["extension"] for row in list_formats(self.engines, "png", ".jpeg")], ["jpg"])

    def test_recursive_scan_skips_generated_folders(self):
        original = self.file("a/source.csv", "x\n1\n")
        self.file("a/Converted/result.json", "[]")
        self.file("b/.file-convert-abc/data.json", "{}")
        self.assertEqual([item.path for item in scan_inputs([self.root], recursive=True)], [original])


if __name__ == "__main__":
    unittest.main()
