#!/usr/bin/env python3
"""Check the native 900Word AT-SPI tree on a private Linux session.

Use a normal binary built with `--features tauri/custom-protocol` after `npm run build`.
On Debian or Ubuntu install at-spi2-core, gir1.2-atspi-2.0, python3-gi,
libglib2.0-bin, dbus, xvfb, xauth, and xdotool, then run with system Python.
"""

import argparse
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def command(*args):
    return subprocess.check_output(args, text=True, timeout=5).strip()


def stop(process, process_group=False):
    if process.poll() is None:
        if process_group:
            os.killpg(process.pid, signal.SIGTERM)
        else:
            process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            if process_group:
                os.killpg(process.pid, signal.SIGKILL)
            else:
                process.kill()
            process.wait()


def session_environment(directory):
    env = {"PATH": os.environ.get("PATH", os.defpath)}
    for key in ("HOME", "TMPDIR", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR"):
        path = directory / key.lower()
        path.mkdir(mode=0o700)
        env[key] = str(path)
    env.update(
        DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={directory / 'no-system-bus'}",
        GTK_MODULES="atk-bridge",
        GTK_USE_PORTAL="0",
        GDK_BACKEND="x11",
        LANG="C.UTF-8",
        LC_ALL="C.UTF-8",
        WORD_ACCESSIBILITY_PRIVATE_SESSION="1",
    )
    return env


def wait_for(description, check, glib, timeout=12):
    context = glib.MainContext.default()
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        while context.pending():
            context.iteration(False)
        try:
            value = check()
            if value:
                return value
        except (glib.Error, subprocess.CalledProcessError):
            # Accessible nodes can be replaced while the WebView changes panels.
            pass
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {description}")


def children(node):
    for index in range(node.get_child_count()):
        child = node.get_child_at_index(index)
        if child:
            yield child


def find(node, predicate):
    if predicate(node):
        return node
    for child in children(node):
        match = find(child, predicate)
        if match:
            return match
    return None


def is_editor(node, atspi):
    role = node.get_role()
    if role not in (atspi.Role.ENTRY, atspi.Role.EMBEDDED) or node.get_name() != "Document editor":
        return False
    if not node.get_state_set().contains(atspi.StateType.SHOWING) or "Text" not in node.get_interfaces():
        return False
    if role == atspi.Role.ENTRY:
        return True
    # Ubuntu 22.04 WebKitGTK 2.50.4 reports EMBEDDED for the editable div.
    # Require both its author-supplied and computed textbox semantics.
    attrs = node.get_attributes()
    return (attrs.get("toolkit") == "WebKitGTK" and attrs.get("xml-roles") == "textbox"
            and attrs.get("computed-role") == "textbox" and attrs.get("readonly") == "false")


def check_in_session(binary):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    command("gdbus", "call", "--session", "--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus",
            "--method", "org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled", "<true>")
    Atspi.init()
    draft_text = "Synthetic accessibility draft"
    app = subprocess.Popen([str(binary)], stdin=subprocess.DEVNULL)
    try:
        desktop = Atspi.get_desktop(0)
        application = wait_for("the 900Word AT-SPI application", lambda: next(
            (node for node in children(desktop) if node.get_process_id() == app.pid), None), GLib)
        window = wait_for("the 900Word X11 window", lambda: command(
            "xdotool", "search", "--all", "--onlyvisible", "--pid", str(app.pid), "--name", "^900Word$"), GLib)
        command("xdotool", "windowfocus", "--sync", window.splitlines()[0])

        def matching(parent, role, name):
            return find(parent, lambda node: node.get_role() == role and node.get_name() == name
                        and node.get_state_set().contains(Atspi.StateType.SHOWING))

        def editor():
            return find(application, lambda node: is_editor(node, Atspi))

        def focused(node):
            return node and node.get_state_set().contains(Atspi.StateType.FOCUSED)

        def blank_document():
            button = matching(application, Atspi.Role.PUSH_BUTTON, "Blank document")
            if button:
                states = button.get_state_set()
                if states.contains(Atspi.StateType.ENABLED) and states.contains(Atspi.StateType.SENSITIVE):
                    return button
            return None

        # The menu can appear before the initial document action completes.
        start = wait_for("the enabled Blank document button", blank_document, GLib)
        if not start.do_action(0):
            raise RuntimeError("AT-SPI could not activate Blank document")
        editable = wait_for("the named text editor after activating Blank document", editor, GLib)
        print(f"Document editor AT-SPI role: {editable.get_role_name()}", flush=True)
        states = editable.get_state_set()
        if not states.contains(Atspi.StateType.EDITABLE) or not states.contains(Atspi.StateType.MULTI_LINE):
            raise RuntimeError("The editor is missing editable or multiline state")
        if not editable.grab_focus():
            raise RuntimeError("AT-SPI could not focus the editor")
        wait_for("editor focus", lambda: focused(editor()), GLib)
        command("xdotool", "type", "--clearmodifiers", draft_text)

        def contains_draft():
            text = editor()
            return text and text.get_text(0, -1).rstrip("\n") == draft_text

        def has_selection():
            text = editor()
            if not text or not text.get_n_selections():
                return False
            selection = text.get_selection(0)
            return text.get_text(selection.start_offset, selection.end_offset).rstrip("\n") == draft_text

        wait_for("typed text in the accessibility tree", contains_draft, GLib)
        print("AT-SPI focused the editable multiline Document editor and read the typed text.", flush=True)

        def draft_dialog():
            return matching(application, Atspi.Role.DIALOG, "Unsaved changes")

        def open_draft_dialog():
            command("xdotool", "key", "--clearmodifiers", "ctrl+n")
            dialog = wait_for("the Unsaved changes dialog", draft_dialog, GLib)
            if not dialog.get_state_set().contains(Atspi.StateType.MODAL) or not dialog.get_description():
                raise RuntimeError("The draft dialog is missing modal state or a description")
            wait_for("initial Cancel focus", lambda: focused(matching(dialog, Atspi.Role.PUSH_BUTTON, "Cancel")), GLib)
            return dialog

        def cancel_draft_dialog(restore_description, restored):
            command("xdotool", "key", "--clearmodifiers", "Escape")
            wait_for("dialog dismissal", lambda: not draft_dialog(), GLib)
            wait_for(f"restored editor focus and {restore_description}", lambda: focused(editor()) and restored(), GLib)
            if not contains_draft():
                raise RuntimeError("The draft changed after cancellation")
            print(f"Escape dismissed the dialog and restored editor focus and {restore_description}.", flush=True)

        original_caret = editor().get_caret_offset()
        dialog = open_draft_dialog()
        print(f"AT-SPI exposed a modal Unsaved changes dialog with focused Cancel. {dialog.get_description()}", flush=True)
        for key, button in (("Shift+Tab", "Save"), ("Tab", "Cancel"), ("Tab", "Discard"), ("Shift+Tab", "Cancel")):
            command("xdotool", "key", "--clearmodifiers", key)
            wait_for(f"{key} to focus {button}", lambda: focused(matching(dialog, Atspi.Role.PUSH_BUTTON, button)), GLib)
        print("Tab and Shift+Tab moved focus among the draft choices in both directions.", flush=True)
        cancel_draft_dialog(
            "the caret", lambda: editor().get_n_selections() == 0 and editor().get_caret_offset() == original_caret,
        )

        command("xdotool", "key", "--clearmodifiers", "ctrl+a")
        wait_for("the selected draft", has_selection, GLib)
        open_draft_dialog()
        cancel_draft_dialog("the selected draft", has_selection)
    finally:
        stop(app)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="compiled nine-hundred-word binary")
    parser.add_argument("--internal-session", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if sys.platform != "linux":
        parser.error("this accessibility check requires Linux")
    if not binary.is_file() or not os.access(binary, os.X_OK) or binary.name != "nine-hundred-word":
        parser.error("provide the compiled nine-hundred-word binary")
    for tool in ("dbus-run-session", "gdbus", "xdotool", "xvfb-run", "Xvfb", "xauth"):
        if not shutil.which(tool):
            parser.error(f"missing command: {tool}")
    try:
        if args.internal_session:
            if os.environ.get("WORD_ACCESSIBILITY_PRIVATE_SESSION") != "1":
                parser.error("launch this check without internal options to create a private session")
            check_in_session(binary)
        else:
            with tempfile.TemporaryDirectory(prefix="900word-a11y-", dir="/tmp") as directory:
                session = subprocess.Popen(
                    ["dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1280x960x24 -nolisten tcp",
                     sys.executable, str(Path(__file__).resolve()), "--internal-session", str(binary)],
                    env=session_environment(Path(directory)), start_new_session=True,
                )
                try:
                    if session.wait(timeout=75):
                        raise RuntimeError("the isolated accessibility session failed")
                finally:
                    stop(session, process_group=True)
    except (ImportError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Linux accessibility check failed: {error}\n")


if __name__ == "__main__":
    main()
