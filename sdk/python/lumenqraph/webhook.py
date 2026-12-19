"""Webhook signature verification utilities.

The Lumenqraph server signs `"{timestamp}.{raw_body}"` with the subscription secret
and sends the result as::

    X-Lumenqraph-Signature: t=<timestamp>,v1=<hex>

This module provides :func:`verify_webhook_signature` to validate that header
in constant time using :mod:`hmac` from the Python standard library, with
replay protection via timestamp validation.
"""

import hmac
import hashlib
import time
from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional


@dataclass
class WebhookSubscription:
    """A webhook subscription as returned by the Lumenqraph API.

    Mirrors the server's ``WebhookSubscription`` model.  Note that the signing
    secret is *not* part of this model: it is returned only once, from the
    create call (see :class:`WebhookCreated`).
    """

    id: str
    url: str
    kind: str
    active: bool
    created_at: str
    contract_id: Optional[str] = None
    event_name: Optional[str] = None
    contract_ids: List[str] = field(default_factory=list)
    event_names: List[str] = field(default_factory=list)
    filter: Optional[Dict[str, Any]] = None

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "WebhookSubscription":
        """Build a :class:`WebhookSubscription` from a raw API response dict."""
        return cls(
            id=data["id"],
            url=data["url"],
            kind=data["kind"],
            active=data["active"],
            created_at=data["created_at"],
            contract_id=data.get("contract_id"),
            event_name=data.get("event_name"),
            contract_ids=list(data.get("contract_ids") or []),
            event_names=list(data.get("event_names") or []),
            filter=data.get("filter"),
        )

    def to_dict(self) -> Dict[str, Any]:
        """Serialise back to the API's JSON shape."""
        return {
            "id": self.id,
            "url": self.url,
            "kind": self.kind,
            "contract_id": self.contract_id,
            "event_name": self.event_name,
            "contract_ids": list(self.contract_ids),
            "event_names": list(self.event_names),
            "filter": self.filter,
            "active": self.active,
            "created_at": self.created_at,
        }


@dataclass
class WebhookCreated(WebhookSubscription):
    """Result of creating a webhook subscription.

    Extends :class:`WebhookSubscription` with the one-time ``secret`` used to
    verify delivery signatures.  The secret is never returned again by the API.
    """

    secret: str = ""

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "WebhookCreated":
        """Build a :class:`WebhookCreated` from a raw API response dict."""
        return cls(
            id=data["id"],
            url=data["url"],
            kind=data["kind"],
            active=data["active"],
            created_at=data["created_at"],
            contract_id=data.get("contract_id"),
            event_name=data.get("event_name"),
            contract_ids=list(data.get("contract_ids") or []),
            event_names=list(data.get("event_names") or []),
            filter=data.get("filter"),
            secret=data.get("secret", ""),
        )

    def to_dict(self) -> Dict[str, Any]:
        """Serialise back to the API's JSON shape, including the secret."""
        result = super().to_dict()
        result["secret"] = self.secret
        return result


def verify_webhook_signature(
    body: str,
    signature_header: str,
    secret: str,
    tolerance_secs: int = 300,
) -> bool:
    """Verify a Lumenqraph webhook delivery signature with replay protection.

    The server computes ``HMAC-SHA256(secret, "{timestamp}.{raw_body}")`` and sends
    the result as ``X-Lumenqraph-Signature: t=<timestamp>,v1=<hex>``.  Pass that
    full header value as *signature_header*.

    This function enforces timestamp freshness to prevent replay attacks. By default,
    signatures older than 5 minutes are rejected. You can customize this via
    *tolerance_secs*.

    Comparison is performed in constant time via :func:`hmac.compare_digest`
    so this function is safe to use in security-sensitive contexts.  It mirrors
    the server-side ``verify_hmac_signature()`` in
    ``lumenqraph-core/src/crypto.rs`` and the ``verifyWebhook`` helper in the
    TypeScript SDK.

    Args:
        body:              Raw HTTP request body as a string.
        signature_header:  Value of the ``X-Lumenqraph-Signature`` header,
                           e.g. ``"t=1727090000,v1=abcdef…"``.
        secret:            The subscription secret returned at creation time.
        tolerance_secs:    Maximum age of the timestamp in seconds (default: 300 = 5 minutes).
                           Set to 0 to disable timestamp validation (not recommended).

    Returns:
        ``True`` if the signature is valid and fresh, ``False`` otherwise.

    Example::

        from lumenqraph import verify_webhook_signature

        # Flask example
        @app.route("/hook", methods=["POST"])
        def webhook():
            sig = request.headers.get("X-Lumenqraph-Signature", "")
            body = request.get_data(as_text=True)
            if not verify_webhook_signature(body, sig, WEBHOOK_SECRET):
                return {"error": "invalid signature"}, 401
            # process payload …
            return {}, 200
    """
    if not signature_header or not secret:
        return False

    return _verify_timestamped_signature(body, signature_header, secret, tolerance_secs)


def _verify_timestamped_signature(
    body: str,
    signature_header: str,
    secret: str,
    tolerance_secs: int,
) -> bool:
    """Verify timestamped signature format: t=<timestamp>,v1=<hex>"""
    # Parse header
    parts = signature_header.split(",")
    timestamp = None
    signatures = []

    for part in parts:
        key_value = part.split("=", 1)
        if len(key_value) != 2:
            continue
        key, value = key_value
        if key == "t":
            try:
                timestamp = int(value)
            except ValueError:
                return False
        elif key == "v1":
            signatures.append(value)

    if timestamp is None or not signatures:
        return False

    # Check timestamp freshness to prevent replay attacks
    if tolerance_secs > 0:
        now = int(time.time())
        age = abs(now - timestamp)
        if age > tolerance_secs:
            return False

    # Construct signed payload: "{timestamp}.{body}"
    signed_payload = f"{timestamp}.{body}"

    # Compute expected signature
    computed_hex = hmac.new(
        secret.encode("utf-8"),
        signed_payload.encode("utf-8"),
        hashlib.sha256,
    ).hexdigest()

    # Check against all provided v1 signatures (supports secret rotation)
    for provided_hex in signatures:
        if hmac.compare_digest(computed_hex, provided_hex):
            return True

    return False
