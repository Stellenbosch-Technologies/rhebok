from __future__ import annotations

import json
import os
import shutil
import subprocess
from pathlib import Path
from typing import Any, Optional

TIMEOUT_SECONDS = 4.0
RHEBOK_BIN = None


def _binary() -> Optional[str]:
    if RHEBOK_BIN:
        candidate = Path(RHEBOK_BIN)
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
        return None
    found = shutil.which("rhebok")
    if found:
        return found
    home = Path.home()
    candidates = [
        home / ".local/bin/rhebok",
        home / ".local/share/rhebok/bin/rhebok",
        home / "Library/Application Support/rhebok/bin/rhebok",
        Path("/opt/homebrew/opt/rhebok/bin/rhebok"),
        Path("/usr/local/opt/rhebok/bin/rhebok"),
    ]
    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return None


def _context(user_message: str, cwd: str) -> Optional[dict[str, Any]]:
    binary = _binary()
    if binary is None:
        return None
    try:
        run = subprocess.run(
            [binary, "context", "--json", "--prehook", "--cwd", cwd],
            input=user_message,
            text=True,
            capture_output=True,
            timeout=TIMEOUT_SECONDS,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if run.returncode != 0:
        return None
    try:
        data = json.loads(run.stdout)
    except ValueError:
        return None
    return data if isinstance(data, dict) else None


def _pre_llm_call(user_message: str = "", **kwargs: Any) -> Optional[dict[str, str]]:
    del kwargs
    if not user_message.strip() or user_message.lstrip().startswith("/"):
        return None
    context = _context(user_message, os.getcwd())
    if context is None:
        return None
    block = context.get("block")
    if not isinstance(block, str) or not block:
        return None
    return {"context": block}


def _on_session_start(**kwargs: Any) -> None:
    del kwargs
    binary = _binary()
    if binary is None:
        return
    try:
        subprocess.Popen(
            [binary, "index"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
            close_fds=True,
        )
    except OSError:
        pass


def _run(binary: str, args: list[str], timeout: float = 20.0) -> str:
    try:
        run = subprocess.run(
            [binary, *args],
            text=True,
            capture_output=True,
            timeout=timeout,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return f"rhebok {args[0]} failed: {exc}"
    return run.stdout.strip() or run.stderr.strip() or f"rhebok {args[0]} produced no output"


def _missing() -> str:
    return (
        "rhebok is not installed; install it from "
        "https://github.com/Stellenbosch-Technologies/rhebok#install"
    )


def _status(_args: str) -> str:
    binary = _binary()
    return _missing() if binary is None else _run(binary, ["status"])


def _search(args: str) -> str:
    binary = _binary()
    query = args.strip()
    if binary is None:
        return "rhebok is not installed; install it from https://github.com/Stellenbosch-Technologies/rhebok#install"
    if not query:
        return "usage: /rhebok-search <query>"
    return _run(binary, ["search", query, "--quality", "3"])


def _index(_args: str) -> str:
    binary = _binary()
    return _missing() if binary is None else _run(binary, ["index"])


def register(ctx: Any) -> None:
    ctx.register_hook("pre_llm_call", _pre_llm_call)
    ctx.register_hook("on_session_start", _on_session_start)
    ctx.register_command("rhebok-status", _status, "Show rhebok status")
    ctx.register_command(
        "rhebok-search",
        _search,
        "Search your knowledge base",
        args_hint="<query>",
    )
    ctx.register_command("rhebok-index", _index, "Index or re-index your knowledge base")