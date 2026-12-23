"""Tests for the Hermes plugin's thin adapter.

Run from the repository root:

    python3 -m unittest discover -s integrations/hermes/tests -v

The tests use a fake `rhebok` on PATH, so they need no Hermes installation
and no model. Every test gets a fresh fake whose log records the arguments and
stdin of each call.
"""

from __future__ import annotations

import importlib.util
import os
import stat
import sys
import tempfile
import time
import unittest
import warnings
from pathlib import Path
from unittest import mock

PLUGIN_DIR = Path(__file__).resolve().parents[1]

_spec = importlib.util.spec_from_file_location(
    "rhebok_hermes_plugin", PLUGIN_DIR / "__init__.py"
)
assert _spec is not None and _spec.loader is not None
plugin = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(plugin)


FAKE_RHEBOK = """#!/bin/sh
log="$FAKE_LOG"
printf '%s\\n' "$*" >> "$log"
case "$1" in
  context)
    printf 'stdin=' >> "$log"
    cat >> "$log"
    printf '\\n' >> "$log"
    if [ -n "$FAKE_INVALID" ]; then
      printf 'not json\\n'
      exit 0
    fi
    if [ -n "$FAKE_EMPTY" ]; then
      printf '{"block": ""}\\n'
      exit 0
    fi
    if [ -n "$FAKE_FAIL" ]; then
      exit 7
    fi
    printf '{"block": "<rhebok-context>fake block</rhebok-context>"}\\n'
    exit 0
    ;;
  index)
    printf 'index\\n' >> "$log"
    ;;
  status|search)
    printf 'fake %s output\\n' "$1"
    ;;
esac
"""


class HermesPluginTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.bin_dir = Path(self.tmp.name) / "bin"
        self.bin_dir.mkdir()
        self.log = Path(self.tmp.name) / "calls.log"
        fake = self.bin_dir / "rhebok"
        fake.write_text(FAKE_RHEBOK)
        fake.chmod(fake.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
        self.env = {
            "PATH": f"{self.bin_dir}{os.pathsep}{os.environ['PATH']}",
            "FAKE_LOG": str(self.log),
        }

    def _run_env(self, **flags: str) -> dict[str, str]:
        env = dict(self.env)
        env.update({key: value for key, value in flags.items() if value})
        return env

    def _call(self, func, **flags: str):
        with mock.patch.dict(os.environ, self._run_env(**flags)):
            result = func()
        return result, self.log.read_text() if self.log.exists() else ""

    def test_inject_returns_the_context_block(self) -> None:
        result, log = self._call(lambda: plugin._pre_llm_call("hello there"))
        self.assertEqual(
            result,
            {"context": "<rhebok-context>fake block</rhebok-context>"},
        )
        self.assertIn("context --json --prehook", log)
        self.assertIn("stdin=hello there", log)

    def test_empty_block_returns_none(self) -> None:
        result, _ = self._call(lambda: plugin._pre_llm_call("hello"), FAKE_EMPTY="1")
        self.assertIsNone(result)

    def test_nonzero_exit_returns_none(self) -> None:
        result, _ = self._call(lambda: plugin._pre_llm_call("hello"), FAKE_FAIL="1")
        self.assertIsNone(result)

    def test_invalid_json_returns_none(self) -> None:
        result, _ = self._call(lambda: plugin._pre_llm_call("hello"), FAKE_INVALID="1")
        self.assertIsNone(result)

    def test_missing_binary_returns_none(self) -> None:
        with mock.patch.dict(os.environ, self.env), mock.patch.object(
            plugin, "_binary", return_value=None
        ):
            self.assertIsNone(plugin._pre_llm_call("hello"))

    def test_slash_command_returns_none_without_calling_rhebok(self) -> None:
        result, log = self._call(lambda: plugin._pre_llm_call("/rhebok-search fox"))
        self.assertIsNone(result)
        self.assertNotIn("context", log)

    def test_empty_message_returns_none_without_calling_rhebok(self) -> None:
        result, log = self._call(lambda: plugin._pre_llm_call("   "))
        self.assertIsNone(result)
        self.assertEqual(log, "")

    def test_session_start_spawns_index(self) -> None:
        with mock.patch.dict(os.environ, self.env), warnings.catch_warnings():
            warnings.simplefilter("ignore", ResourceWarning)
            plugin._on_session_start()
            deadline = time.monotonic() + 3.0
            while time.monotonic() < deadline and not self.log.exists():
                time.sleep(0.02)
        self.assertTrue(self.log.exists(), "rhebok index did not run")
        self.assertIn("index", self.log.read_text())
        time.sleep(0.2)

    def test_status_and_search_commands_call_the_binary(self) -> None:
        with mock.patch.dict(os.environ, self.env):
            self.assertEqual(plugin._status(""), "fake status output")
            self.assertEqual(plugin._search("fox"), "fake search output")

    def test_command_without_a_query_is_usage(self) -> None:
        with mock.patch.dict(os.environ, self.env):
            self.assertIn("usage", plugin._search("   "))


if __name__ == "__main__":
    unittest.main()