from __future__ import annotations

import importlib.util
import tempfile
import time
import unittest
from pathlib import Path


SCRIPT = Path(__file__).with_name("build-embedded-plugin-archives.py")
SPEC = importlib.util.spec_from_file_location("embedded_plugin_archives", SCRIPT)
assert SPEC and SPEC.loader
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class BuildArchiveTests(unittest.TestCase):
    def test_identical_archive_keeps_timestamp(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "plugins"
            destination = root / "bundle.zip"
            source.mkdir()
            (source / "plugin.json").write_text('{"name":"demo"}\n')

            _, _, first_changed = MODULE.build_archive(source, destination)
            first_timestamp = destination.stat().st_mtime_ns
            time.sleep(0.01)
            _, _, second_changed = MODULE.build_archive(source, destination)

            self.assertTrue(first_changed)
            self.assertFalse(second_changed)
            self.assertEqual(destination.stat().st_mtime_ns, first_timestamp)


if __name__ == "__main__":
    unittest.main()
