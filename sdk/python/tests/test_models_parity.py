"""The hand-written result dataclasses track the generated models (#854).

``lumenqraph.models`` is generated from ``openapi.yaml``; the dataclasses in
``lumenqraph.client`` are what ``get_state``, ``get_data``, ``call`` and
``simulate`` return. This test fails when a regenerated model gains, loses or
renames a field the matching dataclass does not follow, so a spec change can
no longer leave the Python types silently out of date.
"""

import dataclasses
import unittest
from typing import Any, Set

from lumenqraph import models
from lumenqraph.client import (
    CallResult,
    Contract,
    ContractData,
    ContractState,
    EventRecord,
    Transfer,
)

# (dataclass, generated model, dataclass-only fields the spec does not list yet)
PAIRS = [
    (Contract, models.Contract, set()),
    (EventRecord, models.EventRecord, set()),
    (Transfer, models.Transfer, {"kind"}),
    (ContractState, models.ContractState, set()),
    (ContractData, models.ContractData, set()),
    (CallResult, models.CallResult, set()),
]


def dataclass_fields(cls: Any) -> Set[str]:
    return {f.name for f in dataclasses.fields(cls)}


class TestDataclassModelParity(unittest.TestCase):
    def test_fields_match_generated_models(self):
        for dc, model, extras in PAIRS:
            with self.subTest(dataclass=dc.__name__):
                dc_names = dataclass_fields(dc)
                model_names = set(model.model_fields)
                self.assertEqual(
                    model_names - dc_names, set(),
                    f"{dc.__name__} is missing fields the generated model has",
                )
                self.assertEqual(
                    dc_names - model_names, extras,
                    f"{dc.__name__} has fields the generated model does not; "
                    "add them to openapi.yaml or to this test's allowlist",
                )


if __name__ == "__main__":
    unittest.main()
