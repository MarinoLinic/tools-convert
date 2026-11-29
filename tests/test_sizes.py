"""Size reporting and estimate invariants."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from file_convert.core import Input, Request, execute, plan
from file_convert.formats import Engines
from file_convert.options import Options
from file_convert.sizes import byte_label, estimate_media_size


class SizeTests(unittest.TestCase):
    def test_copy_reports_original_estimate_and_actual_size(self):
        with TemporaryDirectory() as folder:
            source = Path(folder) / "original.bin"
            source.write_bytes(b"data" * 256)
            engines = Engines()
            item, = plan([Request(Input.file(source), "same")], engines)
            self.assertEqual(item.report()["source_bytes"], 1024)
            self.assertEqual(item.report()["estimated_bytes"], 1024)
            result, = execute([item], engines)
            self.assertEqual(result["status"], "converted")
            self.assertEqual(result["bytes"], 1024)
            self.assertEqual(byte_label(result["bytes"]), "1.0 KiB")

    def test_bit_rate_estimate_matches_requested_encoder_settings(self):
        info = {
            "streams": [
                {"codec_type": "video", "duration": "4"},
                {"codec_type": "audio", "duration": "4", "sample_rate": "48000", "channels": 2},
            ],
            "format": {"duration": "4"},
        }
        self.assertEqual(estimate_media_size("mp4", Options(video_bitrate=800), info), 480000)
        self.assertEqual(estimate_media_size("mp4", Options(video_bitrate=800, audio_codec="none"), info), 400000)
        self.assertEqual(estimate_media_size("wav", Options(audio_codec="pcm24", channels=1), info), 576000)
        self.assertEqual(estimate_media_size("mp3", Options(), info), 120000)
        self.assertIsNone(estimate_media_size("mp4", Options(), info))
        self.assertIsNone(estimate_media_size("flac", Options(), info))
        self.assertEqual(Options().quality, 100)
