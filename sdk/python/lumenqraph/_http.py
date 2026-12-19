"""Blocking HTTP transport shared by the sync and async clients.

Uses only :mod:`urllib` so the SDK has no runtime HTTP dependency. Both clients
build requests with :func:`build_url` / :func:`build_headers` and send them with
:meth:`Transport.send`, so retry, timeout and error-mapping behaviour is
identical across them.
"""

from __future__ import annotations

import email.utils
import json
import platform
import random
import time
import uuid
import urllib.error
import urllib.request
from collections.abc import Iterator, Mapping
from typing import Any, Literal, TypedDict
from urllib.parse import quote, urlencode

from ._version import __version__


class RetryOptions(TypedDict, total=False):
    """Retry policy configuration."""

    max_retries: int
    base_delay_ms: int
    max_delay_ms: int
    timeout_ms: int


class ResolvedRetry(TypedDict):
    """A :class:`RetryOptions` with every field filled in."""

    max_retries: int
    base_delay_ms: int
    max_delay_ms: int
    timeout_ms: int


#: Known machine-readable error codes returned by the API. New codes may be
#: added server-side at any time, so ``LumenqraphError.code`` is typed as
#: ``str | None`` and callers should treat unknown values as opaque strings.
KnownErrorCode = Literal[
    "bad_request",
    "invalid_request",
    "invalid_contract_id",
    "invalid_cursor",
    "invalid_parameter",
    "unauthorized",
    "invalid_api_key",
    "forbidden",
    "not_found",
    "contract_not_found",
    "method_not_allowed",
    "conflict",
    "payload_too_large",
    "rate_limited",
    "internal_error",
    "simulation_failed",
    "service_unavailable",
    "upstream_error",
]


class LumenqraphError(Exception):
    """Error raised for any non-2xx API response (``status`` 0 for network errors).

    Structured fields populated from the response:

    * ``status`` — HTTP status code (``0`` for network errors).
    * ``body`` — parsed response body (JSON when possible, else raw text).
    * ``code`` — the API's machine-readable error code, e.g. ``"rate_limited"``.
    * ``retry_after_seconds`` — parsed ``Retry-After`` header, when present.
    * ``request_id`` — the server's ``X-Request-Id`` header, when present.
    * ``headers`` — all response headers (lower-cased keys).
    """

    def __init__(
        self,
        message: str,
        status: int,
        body: Any,
        *,
        code: str | None = None,
        retry_after_seconds: int | None = None,
        request_id: str | None = None,
        headers: Mapping[str, str] | None = None,
    ):
        super().__init__(message)
        self.status = status
        self.body = body
        self.code: str | None = code
        self.retry_after_seconds: int | None = retry_after_seconds
        self.request_id: str | None = request_id
        self.headers: Mapping[str, str] = dict(headers) if headers else {}
=======


DEFAULT_MAX_RETRIES = 3
DEFAULT_BASE_DELAY_MS = 250
DEFAULT_MAX_DELAY_MS = 30_000
DEFAULT_TIMEOUT_MS = 10_000
RETRYABLE_STATUSES = frozenset({429, 502, 503, 504})


def _is_idempotent_method(method: str) -> bool:
    return method.upper() in {"GET", "HEAD", "PUT", "DELETE"}


def _is_idempotent_url(method: str, url: str) -> bool:
    if _is_idempotent_method(method):
        return True
    m = method.upper()
    if m != "POST":
        return False
    # Safe endpoints
    try:
        from urllib.parse import urlparse
        path = urlparse(url).path
        if path.endswith("/call") or path.endswith("/simulate") or path == "/call" or path == "/simulate":
            return True
    except Exception:
        pass
    return False


def _should_attach_idempotency_key(method: str, url: str) -> bool:
    return method.upper() == "POST" and not _is_idempotent_url(method, url)


def resolve_retry(opts: RetryOptions | None) -> ResolvedRetry:
    """Merge provided retry options with the defaults."""
    opts = opts or {}
    return {
        "max_retries": opts.get("max_retries", DEFAULT_MAX_RETRIES),
        "base_delay_ms": opts.get("base_delay_ms", DEFAULT_BASE_DELAY_MS),
        "max_delay_ms": opts.get("max_delay_ms", DEFAULT_MAX_DELAY_MS),
        "timeout_ms": opts.get("timeout_ms", DEFAULT_TIMEOUT_MS),
    }


def enc(segment: str) -> str:
    """Percent-encode a path segment (contract ids, hashes, webhook ids)."""
    return quote(str(segment), safe="")


def _query_value(value: Any) -> Any:
    if isinstance(value, bool):
        return "true" if value else "false"
    return value


def build_url(base_url: str, path: str, query: Mapping[str, Any] | None = None) -> str:
    """Join ``base_url`` and ``path`` and append non-``None`` query params."""
    url = base_url + path
    if query:
        filtered = {k: _query_value(v) for k, v in query.items() if v is not None}
        if filtered:
            url = f"{url}?{urlencode(filtered)}"
    return url


def sdk_user_agent(app_info: str | None = None) -> str:
    """Build the ``User-Agent`` the SDK sends on every request (#856).

    ``lumenqraph-sdk-py/<version> (python/<version>)``, followed by the
    caller's ``app_info`` (e.g. ``"my-indexer/1.4.0"``) when given.
    """
    agent = f"lumenqraph-sdk-py/{__version__} (python/{platform.python_version()})"
    extra = (app_info or "").strip()
    return f"{agent} {extra}" if extra else agent


def build_headers(
    api_key: str | None,
    accept: str = "application/json",
    user_agent: str | None = None,
) -> dict[str, str]:
    headers = {
        "Content-Type": "application/json",
        "Accept": accept,
        "User-Agent": user_agent or sdk_user_agent(),
    }
    if api_key:
        headers["x-api-key"] = api_key
    return headers


def page_query(
    limit: int | None,
    offset: int,
    after: str | None,
    extra: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    """Build a list-endpoint query. ``offset`` is only sent when non-zero
    (it is deprecated server-side) and never alongside a cursor."""
    query: dict[str, Any] = {"limit": limit, "after": after}
    if offset and not after:
        query["offset"] = offset
    if extra:
        query.update(extra)
    return query


def _parse_body(text: str) -> Any:
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return text


def _error_message(status: int, body: Any, text: str, request_id: str | None = None) -> str:
    if isinstance(body, dict) and isinstance(body.get("error"), str):
        message = f"HTTP {status}: {body['error']}"
    else:
        message = f"HTTP {status}: {text}"
    if request_id:
        message = f"{message} (request_id: {request_id})"
    return message


def _error_code(body: Any) -> str | None:
    """Extract the machine-readable error ``code`` from a parsed error body."""
    if isinstance(body, dict):
        code = body.get("code")
        if isinstance(code, str) and code:
            return code
    return None


def _normalize_headers(headers: Any) -> dict[str, str]:
    """Return response headers as a plain dict with lower-cased keys."""
    if not headers:
        return {}
    try:
        items = headers.items()
    except AttributeError:
        return {}
    return {str(k).lower(): str(v) for k, v in items}


def _retry_after_seconds(header: str | None) -> int | None:
    """Parse a ``Retry-After`` header (delta-seconds or HTTP-date) to seconds."""
    ms = _retry_after_ms(header)
    if ms is None:
        return None
    return max(0, int(round(ms / 1000.0)))


def _error_from_response(status: int, text: str, headers: Any) -> LumenqraphError:
    """Build a :class:`LumenqraphError` from a raw HTTP error response."""
    parsed = _parse_body(text)
    normalized = _normalize_headers(headers)
    request_id = normalized.get("x-request-id") or None
    return LumenqraphError(
        _error_message(status, parsed, text, request_id),
        status,
        parsed,
        code=_error_code(parsed),
        retry_after_seconds=_retry_after_seconds(normalized.get("retry-after")),
        request_id=request_id,
        headers=normalized,
    )
=======


def _retry_after_ms(header: str | None) -> int | None:
    """Parse a ``Retry-After`` header (delta-seconds or HTTP-date) to ms."""
    if not header:
        return None
    header = header.strip()
    if header.isdigit():
        return int(header) * 1000
    try:
        when = email.utils.parsedate_to_datetime(header)
    except (TypeError, ValueError):
        return None
    return max(0, int((when.timestamp() - time.time()) * 1000))


def _full_jitter(ceiling_ms: int) -> int:
    """Pick a delay uniformly in ``[0, ceiling_ms]`` (AWS "full jitter").

    Spreads retries from many clients apart so they do not all hit the server
    again at the same instant. Kept as a module function so tests can pin it.
    """
    return random.randint(0, max(0, ceiling_ms))


class _TransientError(Exception):
    """Internal: one attempt failed in a way that may be retried.

    ``error`` is what the caller gets if no retry is made. ``retry_after_ms``
    is the server's ``Retry-After`` hint, when it sent one.
    """

    def __init__(self, error: LumenqraphError, retry_after_ms: int | None = None):
        super().__init__(str(error))
        self.error = error
        self.retry_after_ms = retry_after_ms


class Transport:
    """Sends requests with retry/backoff and maps failures to :class:`LumenqraphError`.

    The work is split so the sync and async clients share one policy:

    * :meth:`prepare_headers` runs once per logical request, so every retry
      carries the same ``Idempotency-Key``.
    * :meth:`send_once` makes exactly one HTTP attempt and raises
      :class:`_TransientError` for retryable failures.
    * :meth:`retry_delay_ms` computes the wait before the next attempt.

    :meth:`send` loops with a blocking sleep. The async client runs
    :meth:`send_once` in an executor and awaits its own sleep, so cancelling
    the task stops further attempts.
    """

    def __init__(self, retry: ResolvedRetry):
        self.retry = retry

    def retry_delay_ms(self, attempt: int, retry_after_ms: int | None = None) -> int:
        """Delay before retry number ``attempt + 1``.

        Full jitter over the capped exponential backoff, then floored at the
        server's ``Retry-After`` so the client never retries earlier than asked.
        """
        ceiling = min(self.retry["base_delay_ms"] * (2 ** attempt), self.retry["max_delay_ms"])
        delay = _full_jitter(ceiling)
        if retry_after_ms is not None:
            delay = max(delay, retry_after_ms)
        return delay

    def should_retry(self, method: str, url: str) -> bool:
        """Only idempotent requests are retried (see :func:`_is_idempotent_url`)."""
        return _is_idempotent_url(method, url)

    def prepare_headers(self, method: str, url: str, headers: Mapping[str, str]) -> dict[str, str]:
        """Copy ``headers`` and attach an ``Idempotency-Key`` to non-idempotent POSTs."""
        req_headers = dict(headers)
        if _should_attach_idempotency_key(method, url):
            present = {k.lower() for k in req_headers}
            if "idempotency-key" not in present:
                req_headers["Idempotency-Key"] = str(uuid.uuid4())
        return req_headers

    def _sleep(self, ms: int) -> None:
        time.sleep(ms / 1000.0)

    def send_once(
        self,
        method: str,
        url: str,
        body: bytes | None,
        headers: Mapping[str, str],
        raw: bool = False,
    ) -> Any:
        """Make one HTTP attempt and return the decoded response.

        Raises :class:`_TransientError` for 429/502/503/504 and network errors,
        and :class:`LumenqraphError` for anything else.
        """
        timeout = self.retry["timeout_ms"] / 1000.0
        req = urllib.request.Request(url, data=body, headers=dict(headers), method=method)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                text: str = resp.read().decode("utf-8")
                if raw:
                    return text
                return json.loads(text) if text else None
        except urllib.error.HTTPError as exc:
            status = exc.code
            text = exc.read().decode("utf-8")
            error = _error_from_response(status, text, exc.headers)
            if status in RETRYABLE_STATUSES:
                retry_after = _retry_after_ms(exc.headers.get("Retry-After") if exc.headers else None)
                raise _TransientError(error, retry_after) from None
            raise error from None
        except urllib.error.URLError as exc:
            raise _TransientError(LumenqraphError(f"Network error: {exc.reason}", 0, None)) from None

    def send(
        self,
        method: str,
        url: str,
        body: bytes | None,
        headers: Mapping[str, str],
        raw: bool = False,
    ) -> Any:
        """Send a request with blocking retry/backoff.

        Only idempotent methods (GET, HEAD, PUT, DELETE) and safe POSTs (/call, /simulate)
        are retried on network errors or retryable status codes (429, 502, 503, 504).
        Non-idempotent POSTs are not retried by default; an ``Idempotency-Key`` header
        is attached when absent to enable server-side deduplication.
        """
        req_headers = self.prepare_headers(method, url, headers)
        should_retry = self.should_retry(method, url)
        attempt = 0
        while True:
            try:
                return self.send_once(method, url, body, req_headers, raw)
            except _TransientError as exc:
                if not should_retry or attempt >= self.retry["max_retries"]:
                    raise exc.error from None
                self._sleep(self.retry_delay_ms(attempt, exc.retry_after_ms))
                attempt += 1

    def stream_lines(self, url: str, headers: Mapping[str, str]) -> Iterator[str]:
        """Open a long-lived GET and yield decoded lines (for SSE)."""
        req = urllib.request.Request(url, headers=dict(headers), method="GET")
        try:
            resp = urllib.request.urlopen(req, timeout=None)
        except urllib.error.HTTPError as exc:
            text = exc.read().decode("utf-8")
            raise _error_from_response(exc.code, text, exc.headers) from None
        except urllib.error.URLError as exc:
            raise LumenqraphError(f"Network error: {exc.reason}", 0, None) from None
        with resp:
            for raw_line in resp:
                yield raw_line.decode("utf-8").rstrip("\r\n")


def encode_json(body: Any) -> bytes | None:
    return None if body is None else json.dumps(body).encode("utf-8")


def drop_none(data: Mapping[str, Any]) -> dict[str, Any]:
    """Drop ``None`` values so optional fields are omitted from request bodies."""
    return {k: v for k, v in data.items() if v is not None}


EVENTS_PAGE_QUERY = """
query Events($id: String!, $name: String, $first: Int, $after: String) {
  events(contractId: $id, eventName: $name, first: $first, after: $after) {
    edges { cursor node {
      eventId contractId ledger ledgerClosedAt eventType eventName
      decodedTopics decodedValue enriched txHash inSuccessfulCall
    } }
    pageInfo { hasNextPage endCursor }
  }
}
"""


def graphql_data(body: Any) -> Any:
    """Return ``data`` from a GraphQL response, raising on ``errors``."""
    if not isinstance(body, dict):
        return None
    errors = body.get("errors")
    if errors:
        messages = "; ".join(
            e.get("message", str(e)) if isinstance(e, dict) else str(e) for e in errors
        )
        raise LumenqraphError(f"GraphQL error: {messages}", 200, errors)
    return body.get("data")


def events_page_from_graphql(data: Any) -> dict[str, Any]:
    """Convert a GraphQL ``events`` connection to ``{nodes, end_cursor, has_next_page}``."""
    events = (data or {}).get("events") or {}
    info = events.get("pageInfo") or {}
    return {
        "nodes": [edge["node"] for edge in events.get("edges", [])],
        "end_cursor": info.get("endCursor"),
        "has_next_page": bool(info.get("hasNextPage", False)),
    }


class SseFrame(TypedDict, total=False):
    id: str
    event: str
    data: str


def parse_sse(lines: Iterator[str]) -> Iterator[SseFrame]:
    """Group SSE lines into frames (``id``/``event``/``data``)."""
    frame: SseFrame = {}
    data_lines: list[str] = []
    for line in lines:
        if line == "":
            if data_lines:
                frame["data"] = "\n".join(data_lines)
            if frame:
                yield frame
            frame, data_lines = {}, []
            continue
        if line.startswith(":"):
            continue
        field, _, value = line.partition(":")
        value = value[1:] if value.startswith(" ") else value
        if field == "data":
            data_lines.append(value)
        elif field == "id":
            frame["id"] = value
        elif field == "event":
            frame["event"] = value
    if data_lines:
        frame["data"] = "\n".join(data_lines)
    if frame:
        yield frame
