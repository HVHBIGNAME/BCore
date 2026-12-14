"""Offline migration admission tests; no JVM, downloads or user-world mutation."""
from contextlib import redirect_stderr
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import core
import audit
import prepare
import project


def state(id, name="minecraft:stone", **properties):
    return {"id": id, "name": name, "properties": properties, "default": True}


class MigrationProjectionTests(unittest.TestCase):
    def test_packet_inventory_delta_keeps_state_direction_additions_and_removals(self):
        old = {"play": {"clientbound": {"minecraft:a": {"protocol_id": 0}, "minecraft:removed": {"protocol_id": 1}}}}
        new = {"play": {"clientbound": {"minecraft:a": {"protocol_id": 2}},
                        "serverbound": {"minecraft:added": {"protocol_id": 0}}}}
        rows = audit.packet_changes(old, new)
        self.assertEqual(len(rows), 3)
        self.assertEqual(rows[0]["before"], {"protocol_id": 0})
        self.assertEqual(rows[0]["after"], {"protocol_id": 2})
        self.assertIsNone(rows[1]["after"])
        self.assertIsNone(rows[2]["before"])
        self.assertEqual(rows[2]["direction"], "serverbound")
        self.assertEqual(audit.packet_changes(new, new), [])

    def test_state_mapping_uses_complete_properties_not_names_or_numeric_ids(self):
        old = [state(0, axis="x"), state(1, axis="y"), state(2, axis="z")]
        new = [state(0, axis="z"), state(1, axis="x"), state(2, "minecraft:new")]
        self.assertEqual(project.mapping(old, new), {"0": 1, "1": None, "2": 0})
        self.assertEqual(old[0]["id"], 0)

    def test_ambiguous_or_noncontiguous_ids_are_rejected(self):
        for old, new in [([state(0)], [state(0), state(1)]),
                         ([state(1)], [state(0)]), ([state(0)], [state(2)])]:
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                project.mapping(old, new)

    def test_registry_fingerprint_preserves_version_and_order(self):
        value = {"minecraft": "26.3", "protocol": 777, "states": [state(0), state(1, "minecraft:dirt")]}
        same = {"states": value["states"], "protocol": 777, "minecraft": "26.3"}
        self.assertEqual(project.canonical(value), project.canonical(same))
        self.assertNotEqual(project.canonical(value), project.canonical({**value, "minecraft": "26.2"}))
        self.assertNotEqual(project.canonical(value), project.canonical({**value, "states": value["states"][::-1]}))
        with self.assertRaises(ValueError):
            project.canonical({"density": float("nan")})

    def test_existing_preparation_output_is_rejected_before_network_or_snapshot(self):
        with patch("sys.argv", ["prepare.py", "--output", str(prepare.ROOT / "target")]), \
                patch.object(prepare.native, "download", side_effect=AssertionError("network")), \
                patch.object(prepare, "private_inputs", side_effect=AssertionError("world scan")), \
                redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
            prepare.main()
        self.assertEqual(error.exception.code, 2)

    def test_failed_preparation_cannot_be_used_for_native_capture(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "results.json"
            path.write_text(json.dumps({"status": "fail"}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "did not pass"):
                core.environment(path, "26.3")

    def test_capture_must_match_independent_datagen_state_properties(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            reports = root / "datagen/reports"
            reports.mkdir(parents=True)
            release = {"identity": {"name": "26.3", "protocol_version": 777}, "jar": {"sha256": "jar"}}
            capture = {"minecraft": "26.3", "protocol": 777, "jar_sha256": "jar",
                       "states": [state(0, axis="x")], "registries": {}}
            (root / "registries.json").write_text(json.dumps(capture), encoding="utf-8")
            (reports / "blocks.json").write_text(json.dumps({"minecraft:stone": {"states": [{"id": 0, "properties": {"axis": "y"}}]}}), encoding="utf-8")
            result = {"status": "pass", "jar_sha256": "jar",
                      "capture_sha256": project.native.digest(root / "registries.json"),
                      "reports_sha256": {"datagen/reports/blocks.json": project.native.digest(reports / "blocks.json")}}
            (root / "results.json").write_text(json.dumps(result), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "independent datagen"):
                project.checked_capture(root, release)
            capture["protocol"] = 776
            (root / "registries.json").write_text(json.dumps(capture), encoding="utf-8")
            result["capture_sha256"] = project.native.digest(root / "registries.json")
            (root / "results.json").write_text(json.dumps(result), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "target identity"):
                project.checked_capture(root, release)


if __name__ == "__main__":
    unittest.main()
