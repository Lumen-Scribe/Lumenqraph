"""The SDK identifies itself with a versioned ``User-Agent`` (#856)."""

import io
import platform
import re
import unittest
from pathlib import Path
from typing import Any, List
from unittest.mock import patch

import lumenqraph
from lumenqraph import AsyncLumenqraphClient, LumenqraphClient, sdk_user_agent

from .test_client import URLOPEN, Recorder, ok

EXPECTED = f"lumenqraph-sdk-py/{lumenqraph.__version__} (python/{platform.python_version()})"


class TestVersion(unittest.TestCase):
    def test_version_matches_pyproject(self):
        pyproject = (Path(__file__).resolve().parents[1] / "pyproject.toml").read_text()
        match = re.search(r'^version\s*=\s*"([^"]+)"', pyproject, re.MULTILINE)
        assert match is not None
        self.assertEqual(lumenqraph.__version__, match.group(1))

    def test_sdk_user_agent_format(self):
        self.assertEqual(sdk_user_agent(), EXPECTED)
        self.assertEqual(sdk_user_agent("my-app/2.0"), f"{EXPECTED} my-app/2.0")
        self.assertEqual(sdk_user_agent("   "), EXPECTED)


class TestSyncUserAgent(unittest.TestCase):
    def test_sent_on_get_and_post(self):
        rec = Recorder(ok({}), ok({"contract_id": "C1", "function": "f", "result": None,
                                   "simulated_at_ledger": 1}))
        with patch(URLOPEN, rec):
            lq = LumenqraphClient(base_url="http://test")
            lq.health()
            lq.call("C1", "f")
        self.assertEqual(rec.header("user-agent", 0), EXPECTED)
        self.assertEqual(rec.header("user-agent", 1), EXPECTED)

    def test_app_suffix_appended(self):
        rec = Recorder(ok({}))
        with patch(URLOPEN, rec):
            LumenqraphClient(base_url="http://test", user_agent="my-app/2.0").health()
        self.assertEqual(rec.header("user-agent"), f"{EXPECTED} my-app/2.0")

    def test_sent_on_streaming_requests(self):
        requests: List[Any] = []

        class Stream(io.BytesIO):
            def __enter__(self) -> "Stream":
                return self

            def __exit__(self, *_: Any) -> None:
                self.close()

        def fake_urlopen(req: Any, timeout: Any = None) -> Stream:
            requests.append(req)
            return Stream(b'id: 1\ndata: {"event_id": "e1"}\n\n')

        with patch(URLOPEN, fake_urlopen):
            lq = LumenqraphClient(base_url="http://test", user_agent="streamer/1")
            events = lq.stream_events("C1", reconnect=False)
            self.assertEqual(next(events)["event_id"], "e1")
            events.close()
        self.assertEqual(requests[0].get_header("User-agent"), f"{EXPECTED} streamer/1")
        self.assertEqual(requests[0].get_header("Accept"), "text/event-stream")


class TestAsyncUserAgent(unittest.IsolatedAsyncioTestCase):
    async def test_sent_with_app_suffix(self):
        rec = Recorder(ok({}))
        with patch(URLOPEN, rec):
            lq = AsyncLumenqraphClient(base_url="http://test", user_agent="my-app/2.0")
            await lq.health()
        self.assertEqual(rec.header("user-agent"), f"{EXPECTED} my-app/2.0")


if __name__ == "__main__":
    unittest.main()
