import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

import check_openapi_drift  # noqa: E402


def _base_spec():
    return {
        "openapi": "3.1.0",
        "info": {"title": "Test API", "version": "1.0.0"},
        "paths": {
            "/items": {
                "get": {
                    "operationId": "listItems",
                    "parameters": [
                        {"name": "limit", "in": "query", "required": False, "schema": {"type": "integer"}},
                    ],
                    "responses": {"200": {"description": "ok"}},
                },
                "post": {
                    "operationId": "createItem",
                    "requestBody": {
                        "content": {
                            "application/json": {
                                "schema": {
                                    "type": "object",
                                    "properties": {"name": {"type": "string"}},
                                }
                            }
                        }
                    },
                    "responses": {"201": {"description": "created"}},
                },
            },
            "/items/{id}": {
                "get": {
                    "operationId": "getItem",
                    "parameters": [
                        {"name": "id", "in": "path", "required": True, "schema": {"type": "string"}},
                    ],
                    "responses": {"200": {"description": "ok"}},
                }
            },
        },
        "webhooks": {
            "item.created": {
                "post": {
                    "requestBody": {
                        "content": {
                            "application/json": {
                                "schema": {
                                    "type": "object",
                                    "properties": {
                                        "id": {"type": "string"},
                                        "name": {"type": "string"},
                                    },
                                    "required": ["id"],
                                }
                            }
                        }
                    },
                    "responses": {"200": {"description": "ok"}},
                }
            }
        },
    }


def _write_json(path, data):
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(data, fh, indent=2, sort_keys=True)


def _write_yaml(path, data):
    """Write a minimal YAML document without requiring PyYAML."""
    lines = []

    def emit(value, indent):
        pad = "  " * indent
        if isinstance(value, dict):
            for key, item in value.items():
                if isinstance(item, (dict, list)):
                    lines.append(f"{pad}{key}:")
                    emit(item, indent + 1)
                else:
                    lines.append(f"{pad}{key}: {_scalar(item)}")
        elif isinstance(value, list):
            for item in value:
                if isinstance(item, (dict, list)):
                    lines.append(f"{pad}-")
                    emit(item, indent + 1)
                else:
                    lines.append(f"{pad}- {_scalar(item)}")
        else:
            lines.append(f"{pad}{_scalar(value)}")

    def _scalar(value):
        if value is None:
            return "null"
        if isinstance(value, bool):
            return "true" if value else "false"
        if isinstance(value, (int, float)):
            return str(value)
        text = str(value)
        if text == "" or any(ch in text for ch in ":#{}[],&*!|>'\"%@`"):
            return json.dumps(text)
        return text

    emit(data, 0)
    with open(path, "w", encoding="utf-8") as fh:
        fh.write("\n".join(lines) + "\n")


class CheckOpenapiDriftTests(unittest.TestCase):
    def setUp(self):
        self.tmpdir = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmpdir.cleanup)
        self.root = self.tmpdir.name
        self.committed = os.path.join(self.root, "committed.json")
        self.generated = os.path.join(self.root, "generated.json")

    def _run(self, committed_path=None, generated_path=None):
        committed_path = committed_path or self.committed
        generated_path = generated_path or self.generated
        argv = [
            "check_openapi_drift.py",
            committed_path,
            generated_path,
        ]
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.object(sys, "argv", argv):
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                try:
                    code = check_openapi_drift.main()
                except SystemExit as exc:
                    code = exc.code if isinstance(exc.code, int) else 1
        return code, stdout.getvalue(), stderr.getvalue()

    def test_identical_specs_pass(self):
        spec = _base_spec()
        _write_json(self.committed, spec)
        _write_json(self.generated, spec)

        code, stdout, stderr = self._run()

        self.assertEqual(code, 0, msg=f"stdout={stdout!r} stderr={stderr!r}")
        self.assertEqual(stderr, "")

    def test_identical_yaml_specs_pass(self):
        spec = _base_spec()
        committed_yaml = os.path.join(self.root, "committed.yaml")
        generated_yaml = os.path.join(self.root, "generated.yaml")
        _write_yaml(committed_yaml, spec)
        _write_yaml(generated_yaml, spec)

        code, stdout, stderr = self._run(committed_yaml, generated_yaml)

        self.assertEqual(code, 0, msg=f"stdout={stdout!r} stderr={stderr!r}")

    def test_component_parameter_references_pass(self):
        spec = _base_spec()
        spec["components"] = {
            "parameters": {
                "ItemLimit": {
                    "name": "limit",
                    "in": "query",
                    "required": False,
                    "schema": {"type": "integer"},
                }
            }
        }
        spec["paths"]["/items"]["get"]["parameters"] = [
            {"$ref": "#/components/parameters/ItemLimit"}
        ]
        _write_json(self.committed, spec)
        _write_json(self.generated, spec)

        code, stdout, stderr = self._run()

        self.assertEqual(code, 0, msg=f"stdout={stdout!r} stderr={stderr!r}")

    def test_missing_path_fails(self):
        committed = _base_spec()
        generated = _base_spec()
        del generated["paths"]["/items/{id}"]
        _write_json(self.committed, committed)
        _write_json(self.generated, generated)

        code, stdout, stderr = self._run()

        self.assertNotEqual(code, 0)
        self.assertIn("/items/{id}", stderr)

    def test_undocumented_path_fails(self):
        committed = _base_spec()
        generated = _base_spec()
        generated["paths"]["/extra"] = {
            "get": {
                "operationId": "getExtra",
                "responses": {"200": {"description": "ok"}},
            }
        }
        _write_json(self.committed, committed)
        _write_json(self.generated, generated)

        code, stdout, stderr = self._run()

        self.assertNotEqual(code, 0)
        self.assertIn("/extra", stderr)

    def test_parameter_drift_fails(self):
        committed = _base_spec()
        generated = _base_spec()
        generated["paths"]["/items"]["get"]["parameters"].append(
            {"name": "offset", "in": "query", "required": False, "schema": {"type": "integer"}}
        )
        _write_json(self.committed, committed)
        _write_json(self.generated, generated)

        code, stdout, stderr = self._run()

        self.assertNotEqual(code, 0)
        self.assertIn("offset", stderr)

    def test_response_code_drift_fails(self):
        committed = _base_spec()
        generated = _base_spec()
        del generated["paths"]["/items"]["get"]["responses"]["200"]
        _write_json(self.committed, committed)
        _write_json(self.generated, generated)

        code, stdout, stderr = self._run()

        self.assertNotEqual(code, 0)
        self.assertIn("status '200'", stderr)

    def test_webhook_schema_property_drift_fails(self):
        committed = _base_spec()
        generated = _base_spec()
        committed["components"] = {
            "schemas": {
                "WebhookSubscription": {
                    "type": "object",
                    "properties": {"url": {"type": "string"}},
                }
            }
        }
        generated["components"] = {
            "schemas": {
                "WebhookSubscription": {
                    "type": "object",
                    "properties": {"url": {"type": "string"}},
                }
            }
        }
        schema = generated["components"]["schemas"]["WebhookSubscription"]
        schema["properties"]["extra"] = {"type": "string"}
        _write_json(self.committed, committed)
        _write_json(self.generated, generated)

        code, stdout, stderr = self._run()

        self.assertNotEqual(code, 0)
        self.assertIn("extra", stderr)

    def test_missing_file_returns_error_exit_code(self):
        _write_json(self.committed, _base_spec())
        missing = os.path.join(self.root, "does-not-exist.json")

        code, stdout, stderr = self._run(self.committed, missing)

        self.assertNotEqual(code, 0)
        self.assertTrue(stderr.strip(), msg="expected an error message on stderr")


if __name__ == "__main__":
    unittest.main()