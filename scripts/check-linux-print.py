#!/usr/bin/env python3
"""Cancel 900Word's two synthetic GTK print dialogs on a private X display."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys

from linux_native import private_display, stop, wait_for, xdotool


def print_windows(env):
    return set(xdotool(env, "search", "--onlyvisible", "--name", "^Print$", allow_no_match=True).splitlines())


def cancel_dialogs(binary, directory, env):
    if print_windows(env):
        raise RuntimeError("The test display already contains a Print dialog")
    log = directory / "native-print.log"
    with log.open("w", encoding="utf-8") as output:
        app = subprocess.Popen(
            ["dbus-run-session", "--", str(binary)], env=env, stdin=subprocess.PIPE,
            stdout=output, stderr=subprocess.STDOUT, text=True, start_new_session=True,
        )
        try:
            previous_windows = set()
            for round_number, route in enumerate(("File menu", "Ctrl+P"), 1):
                def find_dialog():
                    if app.poll() is not None:
                        raise RuntimeError("The native print harness exited before the dialog appeared")
                    if f"Check sheet {round_number}:" not in log.read_text(encoding="utf-8", errors="replace"):
                        return None
                    windows = print_windows(env) - previous_windows
                    if len(windows) > 1:
                        raise RuntimeError("More than one Print dialog was visible")
                    return next(iter(windows), None)

                window = wait_for(f"the GTK Print dialog from {route}", find_dialog, 20)
                previous_windows.add(window)
                print(f"{route} opened GTK Print window {window}", flush=True)
                xdotool(env, "windowfocus", "--sync", window)
                xdotool(env, "key", "Escape")
                wait_for(f"the {route} dialog to disappear", lambda: window not in print_windows(env), 5)
                print(f"Escape dismissed the {route} dialog", flush=True)
                # Acknowledge the dismissal in the harness, away from the native dialog.
                app.stdin.write("\n")
                app.stdin.flush()
            if app.wait(timeout=15) != 0:
                raise RuntimeError("The native print harness failed")
        finally:
            stop(app)
            print(log.read_text(encoding="utf-8", errors="replace"), end="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native_print_binary", type=Path)
    args = parser.parse_args()
    binary = args.native_print_binary.resolve()
    if sys.platform != "linux":
        parser.error("this print check requires Linux")
    if not binary.is_file() or not os.access(binary, os.X_OK) or binary.name != "native_print":
        parser.error("provide the compiled native_print example")
    for tool in ("dbus-run-session", "xdotool", "xvfb-run", "Xvfb", "xauth"):
        if shutil.which(tool) is None:
            parser.error(f"missing command: {tool}")
    try:
        with private_display() as (directory, env):
            cancel_dialogs(binary, directory, env)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Linux print check failed: {error}\n")


if __name__ == "__main__":
    main()
