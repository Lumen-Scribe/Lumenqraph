"""Tests for scripts/check_alert_metrics.py."""

import io
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import check_alert_metrics  # noqa: E402


PROMETHEUS_YML = """\
global:
  scrape_interval: 15s

scrape_configs:
  - job_name: 'api'
    static_configs:
      - targets: ['api:8080']
  - job_name: 'worker'
    static_configs:
      - targets: ['worker:8080']
"""


def _alerts_yml(expr: str) -> str:
    return f"""\
groups:
  - name: test
    rules:
      - alert: TestAlert
        expr: {expr}
        for: 5m
        annotations:
          summary: "test alert"
"""


class CheckAlertMetricsTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = self._tmp.name
        self.monitoring_dir = os.path.join(self.root, "monitoring")
        os.makedirs(self.monitoring_dir)
        self.crates_dir = os.path.join(self.root, "crates")
        os.makedirs(self.crates_dir)

        # Patch SERVICE_CRATES so the fake scrape jobs map to fake crates.
        self._crates_patch = mock.patch.object(
            check_alert_metrics,
            "SERVICE_CRATES",
            {"api": "api", "worker": "worker"},
        )
        self._crates_patch.start()

    def tearDown(self):
        self._crates_patch.stop()
        self._tmp.cleanup()

    def _write_prometheus(self, content: str = PROMETHEUS_YML) -> None:
        with open(os.path.join(self.monitoring_dir, "prometheus.yml"), "w") as f:
            f.write(content)

    def _write_alerts(self, expr: str) -> None:
        with open(
            os.path.join(self.monitoring_dir, "prometheus_alerts.yml"), "w"
        ) as f:
            f.write(_alerts_yml(expr))

    def _write_crate_source(self, crate: str, filename: str, content: str) -> None:
        src_dir = os.path.join(self.crates_dir, crate, "src")
        os.makedirs(src_dir, exist_ok=True)
        with open(os.path.join(src_dir, filename), "w") as f:
            f.write(content)

    def _run_main(self) -> tuple[int, str, str]:
        argv = [
            "check_alert_metrics.py",
            "--monitoring-dir",
            self.monitoring_dir,
        ]
        out = io.StringIO()
        err = io.StringIO()
        with mock.patch.object(sys, "argv", argv), mock.patch.object(
            check_alert_metrics, "CRATES_DIR", self.crates_dir
        ), redirect_stdout(out), redirect_stderr(err):
            try:
                rc = check_alert_metrics.main()
            except SystemExit as exc:
                rc = exc.code if isinstance(exc.code, int) else 1
        return rc, out.getvalue(), err.getvalue()

    def test_metric_emitted_by_scraped_crate_passes(self):
        self._write_prometheus()
        self._write_alerts("http_requests_total")
        self._write_crate_source(
            "api",
            "lib.rs",
            'fn f() { metrics::counter!("http_requests_total").increment(1); }\n',
        )

        rc, out, err = self._run_main()
        self.assertEqual(rc, 0, msg=f"stdout={out!r} stderr={err!r}")

    def test_metric_only_emitted_by_unscraped_crate_fails_with_hint(self):
        self._write_prometheus()
        self._write_alerts("orphan_metric_total")
        self._write_crate_source(
            "unscraped",
            "lib.rs",
            'fn f() { metrics::counter!("orphan_metric_total").increment(1); }\n',
        )

        rc, out, err = self._run_main()
        self.assertNotEqual(rc, 0)
        combined = out + err
        self.assertIn("orphan_metric_total", combined)
        # Hint should mention the unscraped crate or scrape config.
        self.assertTrue(
            "unscraped" in combined or "scrape" in combined.lower(),
            msg=f"expected hint in output, got: {combined!r}",
        )

    def test_metric_emitted_nowhere_fails(self):
        self._write_prometheus()
        self._write_alerts("nonexistent_metric_total")
        self._write_crate_source(
            "api",
            "lib.rs",
            'fn f() { metrics::counter!("http_requests_total").increment(1); }\n',
        )

        rc, out, err = self._run_main()
        self.assertNotEqual(rc, 0)
        self.assertIn("nonexistent_metric_total", out + err)

    def test_scrape_job_missing_from_service_crates_fails(self):
        prometheus = """\
scrape_configs:
  - job_name: 'api'
    static_configs:
      - targets: ['api:8080']
  - job_name: 'mystery'
    static_configs:
      - targets: ['mystery:8080']
"""
        self._write_prometheus(prometheus)
        self._write_alerts("http_requests_total")
        self._write_crate_source(
            "api",
            "lib.rs",
            'fn f() { metrics::counter!("http_requests_total").increment(1); }\n',
        )

        rc, out, err = self._run_main()
        self.assertNotEqual(rc, 0)
        self.assertIn("mystery", out + err)

    def test_metric_only_in_annotations_is_ignored(self):
        self._write_prometheus()
        alerts = """\
groups:
  - name: test
    rules:
      - alert: TestAlert
        expr: http_requests_total
        for: 5m
        annotations:
          summary: "see also annotation_only_metric_total"
          description: "annotation_only_metric_total is mentioned here"
"""
        with open(
            os.path.join(self.monitoring_dir, "prometheus_alerts.yml"), "w"
        ) as f:
            f.write(alerts)
        self._write_crate_source(
            "api",
            "lib.rs",
            'fn f() { metrics::counter!("http_requests_total").increment(1); }\n',
        )

        rc, out, err = self._run_main()
        self.assertEqual(rc, 0, msg=f"stdout={out!r} stderr={err!r}")

    def test_metric_inside_cfg_test_module_is_ignored(self):
        self._write_prometheus()
        self._write_alerts("http_requests_total")
        self._write_crate_source(
            "api",
            "lib.rs",
            'fn f() { metrics::counter!("http_requests_total").increment(1); }\n'
            "\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    fn t() {\n"
            '        metrics::counter!("test_only_metric_total").increment(1);\n'
            "    }\n"
            "}\n",
        )

        rc, out, err = self._run_main()
        self.assertEqual(rc, 0, msg=f"stdout={out!r} stderr={err!r}")


if __name__ == "__main__":
    unittest.main()