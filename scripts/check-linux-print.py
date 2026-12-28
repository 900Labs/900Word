#!/usr/bin/env python3
"""Cancel 900Word's two synthetic GTK print dialogs on a private X display."""

import argparse
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def wait_for(description, check, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {description}")


def xdotool(env, *args, allow_no_match=False):
    result = subprocess.run(["xdotool", *args], env=env, text=True, capture_output=True, timeout=5)
    if allow_no_match and result.returncode == 1 and not result.stderr.strip():
        return ""
    if result.returncode:
        raise RuntimeError(f"xdotool {args[0]} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def print_windows(env):
    return set(xdotool(env, "search", "--onlyvisible", "--name", "^Print$", allow_no_match=True).splitlines())


def stop(process):
    if process.poll() is None:
        os.killpg(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()


def isolated_environment(directory):
    env = os.environ.copy()
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "PRINTER", "LPDEST"):
        env.pop(key, None)
    for key in ("HOME", "TMPDIR", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR"):
        env[key] = str(directory / key.lower())
        Path(env[key]).mkdir(mode=0o700)
    env.update(
        DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={directory / 'no-system-bus'}",
        GTK_PRINT_BACKENDS="file",
        GTK_USE_PORTAL="0",
        CUPS_SERVER=str(directory / "no-printer"),
        GDK_BACKEND="x11",
        NO_AT_BRIDGE="1",
        LANG="C.UTF-8",
        LC_ALL="C.UTF-8",
    )
    return env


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


def run(binary):
    with tempfile.TemporaryDirectory(prefix="900word-print-", dir="/tmp") as temp:
        directory = Path(temp)
        env = isolated_environment(directory)
        authority = directory / "Xauthority"
        ready = directory / "display"
        # Hold a separate Xvfb display lease for as long as the stdin pipe is open.
        lease = subprocess.Popen(
            ["xvfb-run", "-a", "-f", str(authority), "-s", "-screen 0 1280x960x24 -nolisten tcp",
             "/bin/sh", "-c", 'printf "%s\\n" "$DISPLAY" > "$1"; cat >/dev/null',
             "xvfb-lease", str(ready)],
            env=env, stdin=subprocess.PIPE, start_new_session=True,
        )
        try:
            def display_is_ready():
                if lease.poll() is not None:
                    raise RuntimeError("The private Xvfb session exited during startup")
                if ready.exists() and authority.is_file():
                    return re.fullmatch(r":\d+", ready.read_text(encoding="ascii").strip())
                return None

            display = wait_for("the private Xvfb session", display_is_ready, 10)
            cancel_dialogs(binary, directory, {**env, "DISPLAY": display.group(), "XAUTHORITY": str(authority)})
        finally:
            lease.stdin.close()
            try:
                lease.wait(timeout=5)
            except subprocess.TimeoutExpired:
                stop(lease)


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
        run(binary)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Linux print check failed: {error}\n")


if __name__ == "__main__":
    main()
