"""Tests for scripts/check_webhook_examples.py."""

import importlib.util
import sys
from pathlib import Path

import pytest


SCRIPT_PATH = Path(__file__).resolve().parent / "check_webhook_examples.py"


def _load_module():
    spec = importlib.util.spec_from_file_location("check_webhook_examples", SCRIPT_PATH)
    module = importlib.util.module_from_spec(spec)
    sys.modules["check_webhook_examples"] = module
    spec.loader.exec_module(module)
    return module


@pytest.fixture()
def mod():
    return _load_module()


def _write(path: Path, content: str) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")
    return path


def _make_example(tmp_path: Path, name: str, body: str) -> Path:
    return _write(tmp_path / "examples" / name, body)


def _make_doc(tmp_path: Path, snippet: str) -> Path:
    return _write(tmp_path / "docs" / "webhooks.md", snippet)


def _example_with_markers(code: str) -> str:
    return (
        "// --- begin doc example ---\n"
        f"{code}\n"
        "// --- end doc example ---\n"
    )


def test_check_doc_snippets_passes_when_matching(mod, tmp_path):
    code = "const payload = { event: 'invoice.paid' };"
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers(code))
    doc = _make_doc(tmp_path, f"```js\n{code}\n```\n")

    mod.EXAMPLES = [example]
    mod.DOC = doc
    mod.SNIPPETS = [("invoice_paid.js", "js")]

    assert mod.check_doc_snippets() is True


def test_check_doc_snippets_fails_when_doc_drifts(mod, tmp_path):
    code = "const payload = { event: 'invoice.paid' };"
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers(code))
    doc = _make_doc(tmp_path, "```js\nconst payload = { event: 'invoice.failed' };\n```\n")

    mod.EXAMPLES = [example]
    mod.DOC = doc
    mod.SNIPPETS = [("invoice_paid.js", "js")]

    assert mod.check_doc_snippets() is False


def test_check_doc_snippets_fails_when_markers_missing(mod, tmp_path):
    example = _make_example(tmp_path, "invoice_paid.js", "const payload = {};\n")
    doc = _make_doc(tmp_path, "```js\nconst payload = {};\n```\n")

    mod.EXAMPLES = [example]
    mod.DOC = doc
    mod.SNIPPETS = [("invoice_paid.js", "js")]

    assert mod.check_doc_snippets() is False


def test_run_suites_reports_failure_on_nonzero_exit(mod, tmp_path, monkeypatch):
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers("const x = 1;"))
    mod.EXAMPLES = [example]
    mod.SUITES = [("node", ["node", str(example)])]

    monkeypatch.setattr(mod.shutil, "which", lambda tool: f"/usr/bin/{tool}")

    class _Result:
        returncode = 1
        stdout = ""
        stderr = "boom"

    monkeypatch.setattr(mod.subprocess, "run", lambda *a, **kw: _Result())

    assert mod.run_suites() is False


def test_run_suites_reports_failure_when_tool_missing(mod, tmp_path, monkeypatch):
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers("const x = 1;"))
    mod.EXAMPLES = [example]
    mod.SUITES = [("node", ["node", str(example)])]

    monkeypatch.setattr(mod.shutil, "which", lambda tool: None)

    def _fail_run(*a, **kw):
        raise AssertionError("subprocess.run should not be called when tool is missing")

    monkeypatch.setattr(mod.subprocess, "run", _fail_run)

    assert mod.run_suites() is False


def test_run_suites_passes_when_all_succeed(mod, tmp_path, monkeypatch):
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers("const x = 1;"))
    mod.EXAMPLES = [example]
    mod.SUITES = [("node", ["node", str(example)])]

    monkeypatch.setattr(mod.shutil, "which", lambda tool: f"/usr/bin/{tool}")

    class _Result:
        returncode = 0
        stdout = ""
        stderr = ""

    monkeypatch.setattr(mod.subprocess, "run", lambda *a, **kw: _Result())

    assert mod.run_suites() is True


def test_main_returns_zero_on_success(mod, tmp_path, monkeypatch):
    code = "const payload = { event: 'invoice.paid' };"
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers(code))
    doc = _make_doc(tmp_path, f"```js\n{code}\n```\n")

    mod.EXAMPLES = [example]
    mod.DOC = doc
    mod.SNIPPETS = [("invoice_paid.js", "js")]
    mod.SUITES = []

    assert mod.main() == 0


def test_main_returns_one_on_failure(mod, tmp_path, monkeypatch):
    code = "const payload = { event: 'invoice.paid' };"
    example = _make_example(tmp_path, "invoice_paid.js", _example_with_markers(code))
    doc = _make_doc(tmp_path, "```js\nconst payload = { event: 'invoice.failed' };\n```\n")

    mod.EXAMPLES = [example]
    mod.DOC = doc
    mod.SNIPPETS = [("invoice_paid.js", "js")]
    mod.SUITES = []

    assert mod.main() == 1