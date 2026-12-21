"""Fixture tests for scripts/check_env_example.py."""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

import pytest


SCRIPT_PATH = Path(__file__).resolve().parent / "check_env_example.py"


def _load_module():
    spec = importlib.util.spec_from_file_location("check_env_example", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules["check_env_example"] = module
    spec.loader.exec_module(module)
    return module


check_env_example = _load_module()


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def _make_repo(tmp_path: Path, env_example: str, rust_sources: dict[str, str]) -> Path:
    repo_root = tmp_path / "repo"
    _write(repo_root / ".env.example", env_example)
    for rel_path, content in rust_sources.items():
        _write(repo_root / "crates" / rel_path, content)
    return repo_root


def _run_main(repo_root: Path, capsys: pytest.CaptureFixture[str]) -> tuple[int, str]:
    exit_code = check_env_example.main(["--repo-root", str(repo_root)])
    captured = capsys.readouterr()
    return exit_code, captured.out + captured.err


def test_passing_when_all_env_vars_documented(tmp_path, capsys):
    env_example = (
        "# Database\n"
        "DATABASE_URL=postgres://localhost/db\n"
        "\n"
        "# Optional, commented out\n"
        "# REDIS_URL=redis://localhost:6379\n"
    )
    rust_sources = {
        "app/src/main.rs": (
            'fn main() {\n'
            '    let db = std::env::var("DATABASE_URL").unwrap();\n'
            '    let redis = std::env::var("REDIS_URL").ok();\n'
            '    println!("{db} {redis:?}");\n'
            '}\n'
        ),
    }
    repo_root = _make_repo(tmp_path, env_example, rust_sources)

    exit_code, output = _run_main(repo_root, capsys)

    assert exit_code == 0, output
    assert "DATABASE_URL" not in output or "missing" not in output.lower()


def test_failing_when_runtime_env_var_missing(tmp_path, capsys):
    env_example = "DATABASE_URL=postgres://localhost/db\n"
    rust_sources = {
        "app/src/main.rs": (
            'fn main() {\n'
            '    let db = std::env::var("DATABASE_URL").unwrap();\n'
            '    let secret = std::env::var("UNDOCUMENTED_SECRET").unwrap();\n'
            '    println!("{db} {secret}");\n'
            '}\n'
        ),
    }
    repo_root = _make_repo(tmp_path, env_example, rust_sources)

    exit_code, output = _run_main(repo_root, capsys)

    assert exit_code != 0
    assert "UNDOCUMENTED_SECRET" in output


def test_allowlisted_test_only_var_is_accepted(tmp_path, capsys):
    env_example = "DATABASE_URL=postgres://localhost/db\n"
    rust_sources = {
        "app/src/main.rs": (
            'fn main() {\n'
            '    let db = std::env::var("DATABASE_URL").unwrap();\n'
            '    println!("{db}");\n'
            '}\n'
        ),
        "app/tests/integration.rs": (
            '#[test]\n'
            'fn uses_test_var() {\n'
            '    let _ = std::env::var("TEST_ONLY_VAR");\n'
            '}\n'
        ),
    }
    repo_root = _make_repo(tmp_path, env_example, rust_sources)

    allowlist = getattr(check_env_example, "ALLOWLIST", None)
    if allowlist is None:
        pytest.skip("check_env_example has no ALLOWLIST attribute")

    # Ensure the test-only var is allowlisted for this fixture.
    original_allowlist = allowlist
    try:
        if isinstance(allowlist, set):
            allowlist.add("TEST_ONLY_VAR")
        elif isinstance(allowlist, list):
            allowlist.append("TEST_ONLY_VAR")
        elif isinstance(allowlist, dict):
            allowlist["TEST_ONLY_VAR"] = "test-only"
        else:
            pytest.skip("Unsupported ALLOWLIST type")

        exit_code, output = _run_main(repo_root, capsys)

        assert exit_code == 0, output
        assert "TEST_ONLY_VAR" not in output or "missing" not in output.lower()
    finally:
        if isinstance(original_allowlist, set):
            original_allowlist.discard("TEST_ONLY_VAR")
        elif isinstance(original_allowlist, list):
            if "TEST_ONLY_VAR" in original_allowlist:
                original_allowlist.remove("TEST_ONLY_VAR")
        elif isinstance(original_allowlist, dict):
            original_allowlist.pop("TEST_ONLY_VAR", None)