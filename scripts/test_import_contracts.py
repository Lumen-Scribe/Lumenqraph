"""Fixture-based tests for scripts/import_contracts.py."""

import importlib.util
import io
import json
import sys
import urllib.error
import urllib.request
from pathlib import Path

import pytest


SCRIPT_PATH = Path(__file__).resolve().parent / "import_contracts.py"


def _load_module():
    spec = importlib.util.spec_from_file_location("import_contracts", SCRIPT_PATH)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope="module")
def import_contracts():
    return _load_module()


def _contract_id(seed: str = "A") -> str:
    """Build a syntactically valid contract id: 'C' + 55 base32 chars."""
    alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
    body = "".join(alphabet[(i + ord(seed)) % len(alphabet)] for i in range(55))
    return "C" + body


# ---------------------------------------------------------------------------
# validate_contract_id
# ---------------------------------------------------------------------------


def test_validate_contract_id_accepts_valid(import_contracts):
    cid = _contract_id()
    assert len(cid) == 56
    assert import_contracts.validate_contract_id(cid) is True


@pytest.mark.parametrize(
    "bad",
    [
        "",
        "C",
        "C" + "A" * 54,  # too short
        "C" + "A" * 56,  # too long
        "X" + "A" * 55,  # wrong prefix
        "C" + "1" * 55,  # invalid base32 chars
        "C" + "a" * 55,  # lowercase not allowed
        "C" + "A" * 54 + "0",  # invalid char at end
    ],
)
def test_validate_contract_id_rejects_malformed(import_contracts, bad):
    assert import_contracts.validate_contract_id(bad) is False


# ---------------------------------------------------------------------------
# group_ids
# ---------------------------------------------------------------------------


def test_group_ids_splits_into_groups_of_at_most_25(import_contracts):
    ids = [f"id{i}" for i in range(60)]
    groups = import_contracts.group_ids(ids)
    assert len(groups) == 3
    assert [len(g) for g in groups] == [25, 25, 10]
    assert [x for g in groups for x in g] == ids


def test_group_ids_empty(import_contracts):
    assert import_contracts.group_ids([]) == []


def test_group_ids_exact_multiple(import_contracts):
    ids = [f"id{i}" for i in range(50)]
    groups = import_contracts.group_ids(ids)
    assert [len(g) for g in groups] == [25, 25]


def test_group_ids_custom_size(import_contracts):
    ids = list(range(7))
    groups = import_contracts.group_ids(ids, size=3)
    assert groups == [[0, 1, 2], [3, 4, 5], [6]]


# ---------------------------------------------------------------------------
# fetch (fake RPC)
# ---------------------------------------------------------------------------


def _page(records, token=None):
    payload = {"_embedded": {"records": records}}
    if token is not None:
        payload["paging_token"] = token
    return payload


def test_fetch_filters_inactive_dedupes_and_paginates(import_contracts, monkeypatch):
    cid_a = _contract_id("A")
    cid_b = _contract_id("B")
    cid_c = _contract_id("C")
    cid_d = _contract_id("D")

    pages = [
        _page(
            [
                {"id": cid_a, "events": 5},
                {"id": cid_b, "events": 0},
                {"id": cid_c, "events": None},
                {"id": cid_a, "events": 3},  # duplicate
            ],
            token="tok-1",
        ),
        _page(
            [
                {"id": cid_d, "events": 2},
                {"id": cid_b, "events": 7},  # previously filtered, now active
            ],
            token="tok-2",
        ),
        _page([], token=None),
    ]

    calls = []

    def fake_fetch_with_retry(url, **kwargs):
        calls.append((url, kwargs))
        return pages[len(calls) - 1]

    monkeypatch.setattr(import_contracts, "fetch_with_retry", fake_fetch_with_retry)

    result = import_contracts.fetch([cid_a, cid_b, cid_c, cid_d], active_only=True)

    assert result == [cid_a, cid_d, cid_b]
    assert len(calls) == 3
    # Pagination token from the first page must be passed to the second call.
    assert "tok-1" in json.dumps(calls[1][1]) or "tok-1" in calls[1][0]
    assert "tok-2" in json.dumps(calls[2][1]) or "tok-2" in calls[2][0]


def test_fetch_active_only_false_keeps_zero_events(import_contracts, monkeypatch):
    cid_a = _contract_id("A")
    cid_b = _contract_id("B")

    monkeypatch.setattr(
        import_contracts,
        "fetch_with_retry",
        lambda url, **kwargs: _page(
            [
                {"id": cid_a, "events": 0},
                {"id": cid_b, "events": None},
            ]
        ),
    )

    result = import_contracts.fetch([cid_a, cid_b], active_only=False)
    assert result == [cid_a, cid_b]


def test_fetch_respects_limit(import_contracts, monkeypatch):
    ids = [_contract_id(chr(ord("A") + i)) for i in range(10)]
    records = [{"id": cid, "events": 1} for cid in ids]

    monkeypatch.setattr(
        import_contracts,
        "fetch_with_retry",
        lambda url, **kwargs: _page(records),
    )

    result = import_contracts.fetch(ids, active_only=True, limit=4)
    assert len(result) == 4
    assert result == ids[:4]


def test_fetch_drops_unknown_ids(import_contracts, monkeypatch):
    cid_a = _contract_id("A")
    cid_b = _contract_id("B")

    monkeypatch.setattr(
        import_contracts,
        "fetch_with_retry",
        lambda url, **kwargs: _page([{"id": cid_a, "events": 1}]),
    )

    result = import_contracts.fetch([cid_a, cid_b], active_only=True)
    assert result == [cid_a]


# ---------------------------------------------------------------------------
# fetch_with_retry
# ---------------------------------------------------------------------------


class _FakeResponse:
    def __init__(self, payload):
        self._data = json.dumps(payload).encode("utf-8")

    def read(self):
        return self._data

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


def test_fetch_with_retry_retries_on_500_then_succeeds(import_contracts, monkeypatch):
    attempts = {"n": 0}
    payload = {"_embedded": {"records": [{"id": _contract_id(), "events": 1}]}}

    def fake_urlopen(url, *args, **kwargs):
        attempts["n"] += 1
        if attempts["n"] == 1:
            raise urllib.error.HTTPError(
                url, 500, "Internal Server Error", hdrs=None, fp=io.BytesIO(b"")
            )
        return _FakeResponse(payload)

    sleeps = []
    monkeypatch.setattr(urllib.request, "urlopen", fake_urlopen)
    monkeypatch.setattr(import_contracts.time, "sleep", lambda s: sleeps.append(s))

    result = import_contracts.fetch_with_retry("https://example.invalid/rpc")

    assert attempts["n"] == 2
    assert result == payload
    assert len(sleeps) == 1
    assert sleeps[0] > 0


def test_fetch_with_retry_raises_after_exhausting_retries(import_contracts, monkeypatch):
    attempts = {"n": 0}

    def fake_urlopen(url, *args, **kwargs):
        attempts["n"] += 1
        raise urllib.error.HTTPError(
            url, 500, "Internal Server Error", hdrs=None, fp=io.BytesIO(b"")
        )

    sleeps = []
    monkeypatch.setattr(urllib.request, "urlopen", fake_urlopen)
    monkeypatch.setattr(import_contracts.time, "sleep", lambda s: sleeps.append(s))

    with pytest.raises(urllib.error.HTTPError):
        import_contracts.fetch_with_retry("https://example.invalid/rpc", max_retries=2)

    assert attempts["n"] == 3
    assert len(sleeps) == 2


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------


def test_main_returns_1_when_no_usable_ids(import_contracts, monkeypatch, capsys):
    monkeypatch.setattr(import_contracts, "fetch", lambda ids, **kw: [])
    monkeypatch.setattr(
        sys, "argv", ["import_contracts.py", _contract_id(), _contract_id("B")]
    )

    rc = import_contracts.main()

    assert rc == 1
    out = capsys.readouterr().out
    assert out.strip() == ""


def test_main_prints_one_comma_separated_line_per_group(import_contracts, monkeypatch, capsys):
    ids = [_contract_id(chr(ord("A") + i)) for i in range(30)]
    monkeypatch.setattr(import_contracts, "fetch", lambda ids, **kw: list(ids))
    monkeypatch.setattr(sys, "argv", ["import_contracts.py", *ids])

    rc = import_contracts.main()

    assert rc == 0
    lines = [line for line in capsys.readouterr().out.splitlines() if line.strip()]
    assert len(lines) == 2
    assert lines[0].split(",") == ids[:25]
    assert lines[1].split(",") == ids[25:]