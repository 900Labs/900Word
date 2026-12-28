"""Private GTK session and process controls for the native Linux test drivers."""

from contextlib import contextmanager
import os
from pathlib import Path
import re
import signal
import subprocess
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


def stop(process):
    if process.poll() is None:
        for sig in (signal.SIGTERM, signal.SIGKILL):
            try:
                os.killpg(process.pid, sig)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=5)
                return
            except subprocess.TimeoutExpired:
                continue
        raise RuntimeError("Private test process did not exit")


def xdotool(env, *args, allow_no_match=False):
    # GTK can destroy a transient window during X_QueryTree. Repeat only the
    # read-only search. A failed tree walk cannot establish dialog dismissal.
    for attempt in range(3):
        result = subprocess.run(["xdotool", *args], env=env, text=True, capture_output=True, timeout=5)
        if (result.returncode and args[0] == "search" and "BadWindow" in result.stderr
                and "X_QueryTree" in result.stderr and attempt < 2):
            time.sleep(0.05)
            continue
        break
    if result.returncode == 1 and allow_no_match and not result.stderr.strip():
        return ""
    if result.returncode:
        raise RuntimeError(f"xdotool {args[0]} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def isolated_environment(directory):
    env = {"PATH": os.environ.get("PATH", os.defpath)}
    for key in ("HOME", "TMPDIR", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR"):
        path = directory / key.lower()
        path.mkdir(mode=0o700)
        env[key] = str(path)
    env.update(
        DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={directory / 'no-system-bus'}",
        CUPS_SERVER=str(directory / "no-printer"), GTK_PRINT_BACKENDS="file",
        GTK_USE_PORTAL="0", GDK_BACKEND="x11", LANG="C.UTF-8", LC_ALL="C.UTF-8",
        NO_AT_BRIDGE="1",
    )
    return env


@contextmanager
def private_display():
    with tempfile.TemporaryDirectory(prefix="900word-gtk-", dir="/tmp") as temp:
        directory = Path(temp)
        env = isolated_environment(directory)
        authority = directory / "Xauthority"
        ready = directory / "display"
        lease = subprocess.Popen(
            ["xvfb-run", "-a", "-f", str(authority), "-s", "-screen 0 1280x960x24 -nolisten tcp",
             "/bin/sh", "-c", 'printf "%s\\n" "$DISPLAY" > "$1"; cat >/dev/null',
             "xvfb-lease", str(ready)],
            env=env, stdin=subprocess.PIPE, start_new_session=True,
        )
        try:
            def display_is_ready():
                if lease.poll() is not None:
                    raise RuntimeError("Private Xvfb exited during startup")
                if ready.exists() and authority.is_file():
                    return re.fullmatch(r":\d+", ready.read_text(encoding="ascii").strip())
                return None

            display = wait_for("the private Xvfb display", display_is_ready, 10)
            yield directory, {**env, "DISPLAY": display.group(), "XAUTHORITY": str(authority)}
        finally:
            lease.stdin.close()
            try:
                lease.wait(timeout=5)
            except subprocess.TimeoutExpired:
                stop(lease)
