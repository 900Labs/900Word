#!/usr/bin/env python3
"""Verify GTK Save As, Open and Cancel with one generated ODT on a private display."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

from linux_native import private_display, stop, wait_for, xdotool


PHASES = (
    ("cancel-save", "Save File"),
    ("cancel-open", "Open File"),
    ("accept-save", "Save File"),
    ("accept-open", "Open File"),
)
EDITOR_TITLE = "900Word Native Chooser Check"


def windows(env, title):
    return set(xdotool(env, "search", "--onlyvisible", "--name", f"^{title}$", allow_no_match=True).splitlines())


def choose_fixture(log, temporary_directory):
    for line in log.splitlines():
        if line.startswith("Chooser fixture "):
            fixture = Path(json.loads(line.removeprefix("Chooser fixture ")))
            if (fixture.parent.parent != temporary_directory or fixture.resolve() != fixture or
                    not re.fullmatch(r"chooser-[a-f0-9]{32}\.odt", fixture.name)):
                raise RuntimeError("The chooser path is outside the private generated fixture directory")
            return fixture
    return None


def exercise_choosers(binary, directory, env):
    log_path = directory / "native-choosers.log"
    with log_path.open("w", encoding="utf-8") as output:
        app = subprocess.Popen(
            ["dbus-run-session", "--", str(binary)], env=env, cwd=directory,
            stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT,
            text=True, start_new_session=True,
        )
        try:
            def read_output():
                if app.poll() is not None:
                    raise RuntimeError("The chooser example exited before the expected dialog")
                return log_path.read_text(encoding="utf-8", errors="replace")

            fixture = wait_for("the generated ODT path", lambda: choose_fixture(read_output(), Path(env["TMPDIR"])), 10)
            editor = wait_for("the private editor window", lambda: windows(env, EDITOR_TITLE), 12)
            if len(editor) != 1 or fixture.exists():
                raise RuntimeError("Expected one editor and a fresh generated path")
            owner = xdotool(env, "getwindowpid", next(iter(editor)))
            if not owner.isdecimal():
                raise RuntimeError("The test editor has no X11 process owner")

            for phase, title in PHASES:
                def active_chooser():
                    if f"Chooser phase {json.dumps(phase)}" not in read_output().splitlines():
                        return None
                    visible = windows(env, title)
                    if len(visible) > 1:
                        raise RuntimeError(f"Multiple {title} dialogs appeared")
                    return next(iter(visible), None)

                # Let the WebView's 18-second assertion report the failed step first.
                window = wait_for(f"{phase} GTK chooser", active_chooser, 22)
                if xdotool(env, "getwindowpid", window) != owner:
                    raise RuntimeError(f"{title} is not owned by the private editor process")
                print(f"{phase}: visible {title} window {window}", flush=True)
                xdotool(env, "windowfocus", "--sync", window)
                if phase.startswith("cancel-"):
                    xdotool(env, "key", "Escape")
                else:
                    if phase == "accept-save" and fixture.exists():
                        raise RuntimeError("Refusing to overwrite an existing file")
                    if phase == "accept-open" and (fixture.is_symlink() or not fixture.is_file()):
                        raise RuntimeError("The exact generated ODT has not been written")
                    # GTK creates the location entry on demand and validates paths asynchronously.
                    xdotool(env, "key", "ctrl+l")
                    time.sleep(0.25)
                    xdotool(env, "key", "ctrl+a")
                    xdotool(env, "type", "--clearmodifiers", "--delay", "3", "--", str(fixture))
                    time.sleep(0.25)
                    xdotool(env, "key", "--delay", "0", "Return")
                wait_for(f"{phase} chooser dismissal", lambda: window not in windows(env, title), 8)
                if phase.startswith("cancel-") and fixture.exists():
                    raise RuntimeError("Cancel unexpectedly wrote the synthetic ODT")
                print(f"{phase}: chooser dismissed", flush=True)
                app.stdin.write(f"{phase}\n")
                app.stdin.flush()

            if app.wait(timeout=15) != 0:
                raise RuntimeError("The native chooser example failed")
        finally:
            stop(app)
            print(log_path.read_text(encoding="utf-8", errors="replace"), end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native_choosers_binary", type=Path)
    args = parser.parse_args()
    binary = args.native_choosers_binary.resolve()
    if sys.platform != "linux":
        parser.error("this file chooser check requires Linux")
    if not binary.is_file() or not os.access(binary, os.X_OK) or binary.name != "native_choosers":
        parser.error("provide the compiled native_choosers example")
    for tool in ("dbus-run-session", "xdotool", "xvfb-run", "Xvfb", "xauth"):
        if shutil.which(tool) is None:
            parser.error(f"missing command: {tool}")
    try:
        with private_display() as (directory, env):
            env["WORD_NATIVE_CHOOSERS_TEST"] = "1"
            exercise_choosers(binary, directory, env)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Linux chooser check failed: {error}\n")


if __name__ == "__main__":
    main()
