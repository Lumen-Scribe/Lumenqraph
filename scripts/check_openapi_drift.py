#!/usr/bin/env python3
"""
OpenAPI document comparison used to verify runtime serialization.

Usage:
    # Compare the runtime document against the canonical spec:
    python3 scripts/check_openapi_drift.py openapi.yaml <(curl -s http://localhost:8080/openapi.json)

    # Compare the JSON emitted by --print-openapi against the canonical spec:
    cargo run -p lumenqraph-api -- --print-openapi > /tmp/generated.json
    python3 scripts/check_openapi_drift.py openapi.yaml /tmp/generated.json

Exit codes:
    0  No drift detected.
    1  Drift detected — paths, methods, parameters, responses, or schemas differ.
    2  Usage error or parse failure.

What is checked:
    - Path set: paths present in the committed spec but missing from the
      generated one, and vice versa (newly added endpoints not yet documented).
    - HTTP methods per path.
    - Query and path parameter names per operation.
    - Required response status codes per operation.
    - Schema properties for the webhook models (`WebhookSubscription`,
      `CreateWebhookRequest`, `UpdateWebhookRequest`): the server's serialized
      field names must match the committed schema properties.

What is intentionally NOT checked:
    - Free-text descriptions, summaries, and examples (cosmetic, not contract).
    - Schema property types and formats (exhaustive schema comparison is noisy
      and prone to false positives from JSON Schema dialect differences between
      hand-authored documents and generated output.
    - Route implementation behavior. The canonical YAML is embedded and served
      by the runtime; this comparison does not infer the contract from handlers.
"""
import json
import sys
import yaml  # PyYAML; available in GitHub Actions ubuntu-latest

# Schemas whose property sets must match the server's serialized fields.
WEBHOOK_SCHEMAS = (
    "WebhookSubscription",
    "CreateWebhookRequest",
    "UpdateWebhookRequest",
)


def load(path: str) -> dict:
    if path == "-":
        content = sys.stdin.read()
    else:
        with open(path) as fh:
            content = fh.read()
    # Try JSON first (generated output), fall back to YAML (committed file).
    try:
        return json.loads(content)
    except json.JSONDecodeError:
        return yaml.safe_load(content)


def ops(spec: dict) -> dict[tuple[str, str], dict]:
    """Return a flat mapping of (path, method) -> operation object."""
    result: dict[tuple[str, str], dict] = {}
    for path, item in (spec.get("paths") or {}).items():
        for method in ("get", "post", "put", "patch", "delete", "head", "options"):
            op = item.get(method)
            if op:
                result[(path, method.upper())] = op
    return result


def param_names(op: dict, spec: dict) -> set[str]:
    names = set()
    components = (spec.get("components") or {}).get("parameters") or {}
    for parameter in op.get("parameters") or []:
        if "$ref" in parameter:
            prefix = "#/components/parameters/"
            reference = parameter["$ref"]
            if not reference.startswith(prefix):
                raise ValueError(f"unsupported parameter reference: {reference}")
            parameter = components.get(reference[len(prefix) :])
        if not isinstance(parameter, dict) or not isinstance(
            parameter.get("name"), str
        ):
            raise ValueError("OpenAPI parameter must have a name or resolve to one")
        names.add(parameter["name"])
    return names


def response_codes(op: dict) -> set[str]:
    return set((op.get("responses") or {}).keys())


def schema_properties(spec: dict, name: str) -> set[str] | None:
    """Return the property names of a named schema, or None if absent."""
    schema = ((spec.get("components") or {}).get("schemas") or {}).get(name)
    if not isinstance(schema, dict):
        return None
    return set((schema.get("properties") or {}).keys())


def main() -> int:
    if len(sys.argv) != 3:
        print(
            "Usage: check_openapi_drift.py <committed.yaml> <generated.json>",
            file=sys.stderr,
        )
        return 2

    committed_path, generated_path = sys.argv[1], sys.argv[2]

    try:
        committed = load(committed_path)
        generated = load(generated_path)
    except Exception as exc:
        print(f"error loading spec: {exc}", file=sys.stderr)
        return 2

    committed_ops = ops(committed)
    generated_ops = ops(generated)

    drifts: list[str] = []

    # ---- paths in committed but absent from generated (regression) ----------
    for key in sorted(committed_ops):
        if key not in generated_ops:
            drifts.append(f"MISSING in generated:  {key[1]} {key[0]}")

    # ---- paths in generated but absent from committed (undocumented) --------
    for key in sorted(generated_ops):
        if key not in committed_ops:
            drifts.append(f"UNDOCUMENTED in committed: {key[1]} {key[0]}")

    # ---- parameter drift per shared operation --------------------------------
    for key in sorted(committed_ops.keys() & generated_ops.keys()):
        c_params = param_names(committed_ops[key], committed)
        g_params = param_names(generated_ops[key], generated)

        for p in sorted(c_params - g_params):
            drifts.append(
                f"PARAM removed from generated: {key[1]} {key[0]} -> param '{p}'"
            )
        for p in sorted(g_params - c_params):
            drifts.append(
                f"PARAM added in generated (undocumented): {key[1]} {key[0]} -> param '{p}'"
            )

        c_responses = response_codes(committed_ops[key])
        g_responses = response_codes(generated_ops[key])
        for code in sorted(c_responses - g_responses):
            drifts.append(
                f"RESPONSE removed from generated: {key[1]} {key[0]} -> status '{code}'"
            )
        for code in sorted(g_responses - c_responses):
            drifts.append(
                f"RESPONSE added in generated (undocumented): "
                f"{key[1]} {key[0]} -> status '{code}'"
            )

    # ---- webhook schema property drift ---------------------------------------
    for schema_name in WEBHOOK_SCHEMAS:
        c_props = schema_properties(committed, schema_name)
        g_props = schema_properties(generated, schema_name)

        if c_props is None and g_props is None:
            continue
        if c_props is None:
            drifts.append(
                f"SCHEMA missing in committed: {schema_name} "
                f"(generated has properties {sorted(g_props)})"
            )
            continue
        if g_props is None:
            drifts.append(
                f"SCHEMA missing in generated: {schema_name} "
                f"(committed has properties {sorted(c_props)})"
            )
            continue

        for p in sorted(c_props - g_props):
            drifts.append(
                f"SCHEMA property removed from generated: {schema_name} -> '{p}'"
            )
        for p in sorted(g_props - c_props):
            drifts.append(
                f"SCHEMA property added in generated (undocumented): "
                f"{schema_name} -> '{p}'"
            )

    if drifts:
        print("OpenAPI drift detected:\n", file=sys.stderr)
        for d in drifts:
            print(f"  {d}", file=sys.stderr)
        print(
            "\nCheck the canonical YAML and the runtime serializer.",
            file=sys.stderr,
        )
        return 1

    print("OpenAPI documents match.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
