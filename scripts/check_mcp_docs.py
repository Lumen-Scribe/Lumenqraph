#!/usr/bin/env python3
"""Check that every registered MCP tool is documented.

Extracts the tool names registered in ``crates/lumenqraph-mcp/src/tools.rs``
and verifies that each one is mentioned in ``docs/MCP.md`` and ``README.md``.
Exits non-zero and lists the missing tools otherwise.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
TOOLS_RS = REPO_ROOT / "crates" / "lumenqraph-mcp" / "src" / "tools.rs"
DOCS = [
    REPO_ROOT / "docs" / "MCP.md",
    REPO_ROOT / "README.md",
]

# Matches tool names in the registration list, e.g.
#   "call_contract" => ...
#   name: "call_contract",
#   Tool::new("call_contract", ...)
#   .name("call_contract")
TOOL_NAME_RE = re.compile(r"""["']([a-z][a-z0-9_]+)["']""")


def extract_tool_names(tools_rs: Path) -> list[str]:
    """Return the sorted list of tool names registered in tools.rs."""
    if not tools_rs.is_file():
        raise SystemExit(f"error: tools source not found: {tools_rs}")

    source = tools_rs.read_text(encoding="utf-8")

    # Prefer an explicit registration list if one is present, e.g.
    #   pub const TOOLS: &[&str] = &["call_contract", ...];
    # or a function returning the tool definitions.
    names: set[str] = set()

    # Look for string literals that look like tool names (snake_case) inside
    # the file. Tool names are the only snake_case string literals used as
    # identifiers in the registration table.
    for match in TOOL_NAME_RE.finditer(source):
        candidate = match.group(1)
        if "_" in candidate or candidate in {"simulate_call"}:
            names.add(candidate)

    # Filter out obvious non-tool literals (field names, error messages, etc.)
    # by keeping only names that appear near a tool registration construct.
    registration_re = re.compile(
        r"""(?:Tool::new|name\s*[:=]|=>|\.name\()\s*\(?\s*["']([a-z][a-z0-9_]*)["']"""
    )
    registered = {m.group(1) for m in registration_re.finditer(source)}

    if registered:
        names = registered

    return sorted(names)


def find_missing(tools: list[str], doc: Path) -> list[str]:
    """Return the tools not mentioned in the given document."""
    if not doc.is_file():
        raise SystemExit(f"error: documentation file not found: {doc}")

    text = doc.read_text(encoding="utf-8")
    missing = []
    for tool in tools:
        # Match the tool name as a whole word so that e.g. `get_event` does
        # not match `get_transaction_events`.
        if not re.search(rf"(?<![A-Za-z0-9_]){re.escape(tool)}(?![A-Za-z0-9_])", text):
            missing.append(tool)
    return missing


def main() -> int:
    tools = extract_tool_names(TOOLS_RS)
    if not tools:
        print(
            f"error: no MCP tools found in {TOOLS_RS}; "
            "the extraction pattern may need updating",
            file=sys.stderr,
        )
        return 1

    failed = False
    for doc in DOCS:
        missing = find_missing(tools, doc)
        if missing:
            failed = True
            rel = doc.relative_to(REPO_ROOT)
            print(
                f"error: {rel} is missing documentation for "
                f"{len(missing)} MCP tool(s):",
                file=sys.stderr,
            )
            for name in missing:
                print(f"  - {name}", file=sys.stderr)

    if failed:
        print(
            "\nUpdate docs/MCP.md (and README.md) so every registered MCP tool "
            "is documented with its parameters.",
            file=sys.stderr,
        )
        return 1

    print(f"OK: all {len(tools)} registered MCP tools are documented.")
    return 0


if __name__ == "__main__":
    sys.exit(main())