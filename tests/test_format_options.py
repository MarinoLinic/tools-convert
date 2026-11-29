"""Round trips for same-format conversion and route-specific overrides."""

import codecs
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from file_convert.cli import list_formats, read_manifest
from file_convert.core import Input, Options, Request, execute, plan
from file_convert.formats import Engines


class FormatOptionsTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.engines = Engines()

    def convert(self, *requests):
        items = list(plan(requests, self.engines, self.root / "Converted"))
        return execute(items, self.engines)

    def test_same_format_image_and_compression(self):
        from PIL import Image

        source = self.root / "chart.png"
        Image.new("RGB", (200, 100), "green").save(source)
        original = source.read_bytes()
        choices = list_formats(self.engines, "png", "png")[0]["options"]
        self.assertEqual(choices["compression"]["max"], 9)
        reports = self.convert(
            Request(Input.file(source), "png", Options(width=80, height=80, compression=9)),
            Request(Input.file(source), "png", Options(width=80, height=80, compression=0)),
            Request(Input.file(source), "png", Options(compression=10)),
            Request(Input.file(source), "png", output=source),
        )
        self.assertEqual([report["status"] for report in reports],
                         ["converted", "converted", "blocked", "blocked"])
        self.assertLess(reports[0]["bytes"], reports[1]["bytes"])
        with Image.open(reports[0]["output"]) as image:
            self.assertEqual(image.size, (80, 40))
        self.assertEqual(source.read_bytes(), original)

    def test_jpeg_target_exposes_and_applies_quality_on_a_jpeg_source(self):
        from PIL import Image, ImageChops

        source = self.root / "photo.jpg"
        gradient = Image.linear_gradient("L")
        Image.merge("RGB", (gradient, gradient.rotate(90), ImageChops.difference(gradient, gradient.rotate(90)))).save(
            source, quality=95
        )
        original = source.read_bytes()
        jpeg, = list_formats(self.engines, "jpg", "jpg")
        self.assertEqual((jpeg["options"]["quality"]["min"], jpeg["options"]["quality"]["max"]), (1, 100))
        low, high = self.convert(
            Request(Input.file(source), "jpg", Options(quality=28)),
            Request(Input.file(source), "jpg", Options(quality=95)),
        )
        self.assertEqual([item["status"] for item in (low, high)], ["converted", "converted"])
        self.assertLess(low["bytes"], high["bytes"])
        self.assertEqual(source.read_bytes(), original)

    def test_review_notes_are_distinct_from_unsupported_routes(self):
        pdf_text, = list_formats(self.engines, "pdf", "plain text")
        self.assertIn("Page layout and images", pdf_text["warning"])
        self.assertEqual(list_formats(self.engines, "jpg", "plain text"), [])
        source = self.root / "image.jpg"
        source.write_bytes(b"fixture")
        blocked, = self.convert(Request(Input.file(source), "txt"))
        self.assertEqual(blocked["status"], "blocked")
        self.assertIsNone(blocked["output"])

    def test_manifest_applies_options_to_data_exports(self):
        source = self.root / "table.csv"
        source.write_text("name,count\nOak,20\n", encoding="utf-8")
        manifest = self.root / "batch.json"
        manifest.write_text(json.dumps({"version": 1, "items": [
            {"input": source.name, "to": "csv", "bom": True},
            {"input": source.name, "to": "json", "compact": True},
        ]}), encoding="utf-8")
        csv, structured = self.convert(*read_manifest(manifest, Options()))
        self.assertEqual(csv["status"], "converted")
        self.assertEqual(structured["status"], "converted")
        self.assertTrue(Path(csv["output"]).read_bytes().startswith(codecs.BOM_UTF8))
        self.assertEqual(Path(structured["output"]).read_text(encoding="utf-8"), '[{"name":"Oak","count":"20"}]\n')

    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "requires FFmpeg and FFprobe")
    def test_same_format_mp4_defaults_and_tweaks(self):
        if not {"libx264", "aac", "alac"} <= self.engines.encoders:
            self.skipTest("requires H.264, AAC and ALAC encoding")
        source = self.root / "clip.mp4"
        subprocess.run([self.engines.ffmpeg, "-v", "error", "-f", "lavfi",
                        "-i", "testsrc2=size=160x90:rate=24", "-f", "lavfi",
                        "-i", "sine=sample_rate=44100", "-t", "0.8", "-c:v", "libx264",
                        "-c:a", "aac", str(source)], check=True)
        original = hashlib.sha256(source.read_bytes()).hexdigest()
        normal, tuned, invalid, silent = self.convert(
            Request(Input.file(source), "mp4"),
            Request(Input.file(source), "mp4", Options(width=80, height=80, fps=12,
                                                       audio_codec="alac", sample_rate=48000, channels=1)),
            Request(Input.file(source), "mp4", Options(audio_codec="alac", audio_bitrate=128)),
            Request(Input.file(source), "mp4", Options(audio_codec="none")),
        )
        self.assertEqual([report["status"] for report in (normal, tuned, invalid, silent)],
                         ["converted", "converted", "blocked", "converted"])
        self.assertEqual(normal["codecs"], ["h264", "aac"])
        self.assertEqual((normal["width"], normal["height"]), (160, 90))
        self.assertEqual(tuned["codecs"], ["h264", "alac"])
        self.assertEqual((tuned["width"], tuned["frame_rate"]), (80, "12/1"))
        self.assertLessEqual(abs(tuned["height"] - 45), 1)
        self.assertEqual((tuned["sample_rate"], tuned["channels"]), (48000, 1))
        self.assertEqual(silent["codecs"], ["h264"])
        self.assertIn("does not apply", invalid["error"])
        self.assertEqual(hashlib.sha256(source.read_bytes()).hexdigest(), original)

    @unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "requires FFmpeg and FFprobe")
    def test_unreadable_mp4_is_not_published(self):
        source = self.root / "broken.mp4"
        source.write_bytes(bytes.fromhex("00000018667479706d703432000000006d70343269736f6d"))
        report, = self.convert(Request(Input.file(source), "mp4"))
        self.assertEqual(report["status"], "failed")
        self.assertFalse(Path(report["output"]).exists())
        self.assertTrue(source.exists())


if __name__ == "__main__":
    unittest.main()
