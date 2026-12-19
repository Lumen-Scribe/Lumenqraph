#!/usr/bin/env python3
"""SDK parity check (#855).

Compares the ``operationId`` of every operation in ``openapi.yaml`` with the
public methods of the three SDK clients:

* TypeScript ``LumenqraphClient``       (sdk/typescript/src/index.ts)
* Python ``LumenqraphClient``           (sdk/python/lumenqraph/client.py)
* Python ``AsyncLumenqraphClient``      (sdk/python/lumenqraph/async_client.py)

It fails when:

* the spec has an operation that is neither mapped to SDK methods below nor
  listed in ``EXCLUDED`` with a reason (a new endpoint needs a decision);
* a mapped method is missing from a client (an SDK gap);
* ``MAPPING`` or ``EXCLUDED`` names an operation the spec no longer has;
* an ``SDK_ONLY`` method (a server route the spec does not document yet) is
  missing from a client.

Standard library only, so it runs without installing anything:

    python3 scripts/check_sdk_parity.py
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OPENAPI = ROOT / "openapi.yaml"
TS_CLIENT = ROOT / "sdk" / "typescript" / "src" / "index.ts"
PY_CLIENT = ROOT / "sdk" / "python" / "lumenqraph" / "client.py"
PY_ASYNC_CLIENT = ROOT / "sdk" / "python" / "lumenqraph" / "async_client.py"

# Client keys, in the order of the tuples below.
CLIENTS = ("ts", "py", "py_async")

# operationId -> (TypeScript method, Python method, async Python method).
# None means the client intentionally lacks it; give the reason in GAPS.
MAPPING: dict[str, tuple[str | None, str | None, str | None]] = {
    "getHealth": ("health", "health", "health"),
    "getLivez": ("livez", "livez", "livez"),
    "getReadyz": ("readyz", "readyz", "readyz"),
    "listContracts": ("listContracts", "list_contracts", "list_contracts"),
    "refreshContract": ("refreshContract", "refresh_contract", "refresh_contract"),
    "getContractSdk": ("generateSdk", "generate_sdk", "generate_sdk"),
    "getContractStats": ("getStats", "get_stats", "get_stats"),
    "streamContractEvents": ("streamEvents", "stream_events", None),
    "getContractInterface": ("getInterface", "get_interface", "get_interface"),
    "getContractInterfaceHistory": (
        "getInterfaceHistory", "get_interface_history", "get_interface_history",
    ),
    "getContractInterfaceDiff": ("getInterfaceDiff", "get_interface_diff", "get_interface_diff"),
    "getContractState": ("getState", "get_state", "get_state"),
    "getContractData": ("getData", "get_data", "get_data"),
    "getContractDataKey": ("getDataKey", "get_data_key", "get_data_key"),
    "listContractFunctions": ("listFunctions", "list_functions", "list_functions"),
    "listContractEvents": ("listEvents", "list_events", "list_events"),
    "getEvent": ("getEvent", "get_event", "get_event"),
    "listTransactionEvents": (
        "getTransactionEvents", "get_transaction_events", "get_transaction_events",
    ),
    "listContractTransfers": ("listTransfers", "list_transfers", "list_transfers"),
    "listContractSwaps": ("listSwaps", "list_swaps", "list_swaps"),
    "listContractNftEvents": ("listNftEvents", "list_nft_events", "list_nft_events"),
    "listContractLiquidityEvents": (
        "listLiquidityEvents", "list_liquidity_events", "list_liquidity_events",
    ),
    "callContractFunction": ("call", "call", "call"),
    "simulateContractCall": ("simulate", "simulate", "simulate"),
    "createWebhook": ("createWebhook", "create_webhook", "create_webhook"),
    "listWebhooks": ("listWebhooks", "list_webhooks", "list_webhooks"),
    "deleteWebhook": ("deleteWebhook", "delete_webhook", "delete_webhook"),
    "listWebhookDeliveries": ("listDeliveries", "list_deliveries", "list_deliveries"),
    "redriveWebhook": ("redriveWebhook", "redrive_webhook", "redrive_webhook"),
    "reenableWebhook": ("reenableWebhook", "reenable_webhook", "reenable_webhook"),
    "rotateWebhookSecret": (
        "rotateWebhookSecret", "rotate_webhook_secret", "rotate_webhook_secret",
    ),
    "testWebhook": ("testWebhook", "test_webhook", "test_webhook"),
    "graphql": ("graphql", "graphql", "graphql"),
}

# Known, deliberate per-client gaps: (operationId, client) -> reason.
GAPS: dict[tuple[str, str], str] = {
    ("streamContractEvents", "py_async"): (
        "SSE streaming is sync-only in Python; the async client runs blocking "
        "urllib calls in an executor, which does not suit a long-lived stream"
    ),
}

# Operations the SDKs deliberately do not wrap: operationId -> reason.
EXCLUDED: dict[str, str] = {
    "getMetrics": "Prometheus scrape endpoint for operators, not an API resource",
    "listAdminKeys": "admin API (ADMIN_TOKEN bearer); out of scope for client SDKs",
    "createAdminKey": "admin API (ADMIN_TOKEN bearer); out of scope for client SDKs",
    "revokeAdminKey": "admin API (ADMIN_TOKEN bearer); out of scope for client SDKs",
    "rotateAdminKey": "admin API (ADMIN_TOKEN bearer); out of scope for client SDKs",
}

# Server routes the SDKs wrap although openapi.yaml does not document them yet.
# Each client must keep them. Move an entry to MAPPING once the spec has it.
SDK_ONLY: dict[str, tuple[str, str, str]] = {
    "GET /webhooks/{id}": ("getWebhook", "get_webhook", "get_webhook"),
    "PATCH /webhooks/{id}": ("updateWebhook", "update_webhook", "update_webhook"),
}


def operation_ids(spec_text: str) -> list[str]:
    return re.findall(r"^\s+operationId:\s*['\"]?([A-Za-z_]\w*)", spec_text, re.MULTILINE)


def class_body(text: str, start_marker: str, end_pattern: str) -> str:
    start = text.find(start_marker)
    if start < 0:
        raise SystemExit(f"error: could not find {start_marker!r}")
    end = re.compile(end_pattern, re.MULTILINE).search(text, start + len(start_marker))
    return text[start : end.start() if end else len(text)]


def ts_methods(path: Path) -> set[str]:
    body = class_body(path.read_text(), "export class LumenqraphClient {", r"^\}")
    names = set()
    # Members sit at a two-space indent; skip private members and fields.
    for match in re.finditer(
        r"^  (?!private\b)(?:async\s+)?\*?\s*([A-Za-z_]\w*)\s*(?:<[^(\n]*>)?\(",
        body,
        re.MULTILINE,
    ):
        names.add(match.group(1))
    names.discard("constructor")
    return names


def py_methods(path: Path, class_name: str) -> set[str]:
    body = class_body(path.read_text(), f"class {class_name}", r"^(?:class|def|async def) ")
    return {
        m.group(1)
        for m in re.finditer(r"^    (?:async\s+)?def ([A-Za-z]\w*)\(", body, re.MULTILINE)
    }


def main() -> int:
    spec_ops = operation_ids(OPENAPI.read_text())
    if not spec_ops:
        print(f"error: no operationIds found in {OPENAPI}", file=sys.stderr)
        return 2

    methods = {
        "ts": ts_methods(TS_CLIENT),
        "py": py_methods(PY_CLIENT, "LumenqraphClient"),
        "py_async": py_methods(PY_ASYNC_CLIENT, "AsyncLumenqraphClient"),
    }
    labels = {
        "ts": "TypeScript LumenqraphClient",
        "py": "Python LumenqraphClient",
        "py_async": "Python AsyncLumenqraphClient",
    }

    problems: list[str] = []
    spec_set = set(spec_ops)

    for op in spec_ops:
        if op in EXCLUDED:
            continue
        if op not in MAPPING:
            problems.append(
                f"operationId '{op}' has no SDK mapping: add methods to the SDKs and to "
                "MAPPING in scripts/check_sdk_parity.py, or list it in EXCLUDED with a reason"
            )
            continue
        for client, name in zip(CLIENTS, MAPPING[op]):
            if name is None:
                if (op, client) not in GAPS:
                    problems.append(f"{labels[client]}: '{op}' is mapped to None without a GAPS reason")
                continue
            if name not in methods[client]:
                problems.append(f"{labels[client]} is missing '{name}' (operationId '{op}')")

    for op in sorted(set(MAPPING) | set(EXCLUDED)):
        if op not in spec_set:
            problems.append(f"'{op}' is listed in scripts/check_sdk_parity.py but not in openapi.yaml")
    for op in set(MAPPING) & set(EXCLUDED):
        problems.append(f"'{op}' is in both MAPPING and EXCLUDED")

    for route, names in SDK_ONLY.items():
        for client, name in zip(CLIENTS, names):
            if name not in methods[client]:
                problems.append(f"{labels[client]} is missing '{name}' ({route})")

    if problems:
        print("SDK parity check failed:\n", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1

    covered = len(spec_set) - len(EXCLUDED)
    print(
        f"SDK parity OK: {covered} operations covered by all SDKs "
        f"({len(EXCLUDED)} excluded, {len(GAPS)} documented gap(s), "
        f"{len(SDK_ONLY)} SDK-only route(s))."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
