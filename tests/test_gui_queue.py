import queue
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

from file_convert.gui import App


class TestReportDelivery(unittest.TestCase):
    def app(self, count):
        app = App.__new__(App)
        app.running = True
        app.closing = False
        app.events = queue.Queue()
        app.root = Mock()
        app.rows = {str(index): SimpleNamespace(status="Queued", result=None, source_bytes=None)
                    for index in range(count)}
        app.finished = 0
        app.paint = Mock()
        app.update_controls = Mock()
        app.update_progress = Mock()
        app.refresh = Mock()
        return app

    def test_burst_yields_before_completion_and_preserves_reports(self):
        app = self.app(130)
        for key in app.rows:
            app.events.put((key, {"status": "running"}))
            app.events.put((key, {
                "status": "converted", "bytes": 31,
                "source_bytes": 82, "output": "export/example.json",
            }))
        app.events.put((None, {}))

        app.drain()
        self.assertTrue(app.running)
        self.assertLessEqual(app.paint.call_count, 96)
        self.assertEqual(app.root.after.call_args.args, (1, app.drain))
        self.assertEqual(app.update_controls.call_count, 1)

        while app.running:
            app.drain()

        self.assertEqual(app.finished, 130)
        self.assertEqual(app.paint.call_count, 260)
        self.assertTrue(all(row.status == "Converted" and row.source_bytes == 82
                            for row in app.rows.values()))
        self.assertEqual(app.last_output, Path("export"))
        app.refresh.assert_called_once()

    def test_partial_batch_waits_for_worker_and_delivers_cancellation(self):
        app = self.app(2)
        app.events.put(("0", {"status": "running"}))
        app.drain()
        self.assertTrue(app.running)
        self.assertEqual(app.finished, 0)
        self.assertEqual(app.root.after.call_args.args, (35, app.drain))

        app.events.put(("0", {"status": "failed", "error": "Cannot decode fixture."}))
        app.events.put(("1", {"status": "canceled"}))
        app.events.put((None, {}))
        app.drain()
        self.assertFalse(app.running)
        self.assertEqual(app.finished, 2)
        self.assertEqual(app.rows["0"].result["error"], "Cannot decode fixture.")
        self.assertEqual(app.rows["1"].status, "Canceled")
