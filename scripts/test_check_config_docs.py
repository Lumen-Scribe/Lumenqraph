"""Fixture tests for scripts/check_config_docs.py."""

from __future__ import annotations

import importlib.util
import io
import sys
from contextlib import redirect_stdout
from pathlib import Path

import pytest


SCRIPT_PATH = Path(__file__).resolve().parent / "check_config_docs.py"


def _load_module():
    spec = importlib.util.spec_from_file_location("check_config_docs", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules["check_config_docs"] = module
    spec.loader.exec_module(module)
    return module


check_config_docs = _load_module()


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def _run(repo_root: Path) -> tuple[int, str]:
    buf = io.StringIO()
    with redirect_stdout(buf):
        code = check_config_docs.main(["--repo-root", str(repo_root)])
    return code, buf.getvalue()


def _make_repo(tmp_path: Path, docs: str, rust_sources: dict[str, str]) -> Path:
    repo = tmp_path / "repo"
    _write(repo / "docs" / "CONFIGURATION.md", docs)
    for rel, content in rust_sources.items():
        _write(repo / "crates" / rel, content)
    return repo


def test_passing_case(tmp_path: Path) -> None:
    docs = "# Configuration\n\n- `DATABASE_URL`\n- `REDIS_URL`\n"
    rust = {
        "app/src/config.rs": (
            'pub const DATABASE_URL: &str = "DATABASE_URL";\n'
            'pub const REDIS_URL: &str = "REDIS_URL";\n'
        )
    }
    repo = _make_repo(tmp_path, docs, rust)
    code, out = _run(repo)
    assert code == 0, out


def test_failing_case_missing_from_docs(tmp_path: Path) -> None:
    docs = "# Configuration\n\n- `DATABASE_URL`\n"
    rust = {
        "app/src/config.rs": (
            'pub const DATABASE_URL: &str = "DATABASE_URL";\n'
            'pub const REDIS_URL: &str = "REDIS_URL";\n'
        )
    }
    repo = _make_repo(tmp_path, docs, rust)
    code, out = _run(repo)
    assert code != 0
    assert "REDIS_URL" in out


def test_failing_case_stale_documented_name(tmp_path: Path) -> None:
    docs = "# Configuration\n\n- `DATABASE_URL`\n- `LEGACY_FLAG`\n"
    rust = {
        "app/src/config.rs": (
            'pub const DATABASE_URL: &str = "DATABASE_URL";\n'
        )
    }
    repo = _make_repo(tmp_path, docs, rust)
    code, out = _run(repo)
    assert code != 0
    assert "LEGACY_FLAG" in out


def test_cfg_test_block_is_ignored(tmp_path: Path) -> None:
    docs = "# Configuration\n\n- `DATABASE_URL`\n"
    rust = {
        "app/src/config.rs": (
            'pub const DATABASE_URL: &str = "DATABASE_URL";\n'
            "#[cfg(test)]\n"
            "mod tests {\n"
            '    const TEST_ONLY: &str = "TEST_ONLY";\n'
            "}\n"
        )
    }
    repo = _make_repo(tmp_path, docs, rust)
    code, out = _run(repo)
    assert code == 0, out


def test_allowlisted_name_is_ignored(tmp_path: Path) -> None:
    docs = "# Configuration\n\n- `DATABASE_URL`\n"
    rust = {
        "app/src/config.rs": (
            'pub const DATABASE_URL: &str = "DATABASE_URL";\n'
            'pub const INTERNAL_ONLY: &str = "INTERNAL_ONLY";\n'
        )
    }
    repo = _make_repo(tmp_path, docs, rust)
    allowlist = getattr(check_config_docs, "ALLOWLIST", None)
    if allowlist is None:
        pytest.skip("check_config_docs has no ALLOWLIST")
    allowlist.add("INTERNAL_ONLY")
    try:
        code, out = _run(repo)
    finally:
        allowlist.discard("INTERNAL_ONLY")
    assert code == 0, out