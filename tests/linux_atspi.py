"""Exercise the actual Linux GUI from an isolated screen reader session."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def descendants(node):
    yield node
    for child in node:
        if child:
            yield from descendants(child)


def exercise(binary):
    import dbus

    service = dbus.SessionBus().get_object("org.a11y.Bus", "/org/a11y/bus")
    props = dbus.Interface(service, "org.freedesktop.DBus.Properties")
    props.Set("org.a11y.Status", "IsEnabled", dbus.Boolean(True))
    props.Set("org.a11y.Status", "ScreenReaderEnabled", dbus.Boolean(True))

    import pyatspi

    desktop = pyatspi.Registry.getDesktop(0)
    # This Windows-only module produces a real empty dashboard on Linux
    # without invoking a package manager or making network requests.
    process = subprocess.Popen(
        [binary, "--gui", "--check", "--only", "epic-games-launcher", "--language", "en"]
    )

    def find(label):
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError(f"GUI exited with code {process.returncode}")
            for node in descendants(desktop):
                if node.name == label:
                    return node
            time.sleep(0.1)
        raise TimeoutError(f"AT-SPI could not find {label!r}")

    try:
        # Navigate by accessibility actions and check that the tree was updated.
        if not find("Up to date · 0").queryAction().doAction(0):
            raise RuntimeError("AT-SPI could not activate the dashboard counter")
        find("No modules match these filters.")
        if not find("Settings").queryAction().doAction(0):
            raise RuntimeError("AT-SPI could not activate Settings")
        find("Appearance")
        find("Language")
        print("AT-SPI opened the up-to-date module list and exposed Settings controls")
    finally:
        process.terminate()
        process.wait(timeout=5)


def run_isolated(binary):
    with tempfile.TemporaryDirectory() as home:
        runtime = Path(home) / "run"
        runtime.mkdir(mode=0o700)
        env = dict(
            os.environ,
            HOME=home,
            XDG_RUNTIME_DIR=str(runtime),
            LIBGL_ALWAYS_SOFTWARE="1",
            WGPU_BACKEND="vulkan",
        )
        for key in (
            "AT_SPI_BUS_ADDRESS", "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY",
            "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
        ):
            env.pop(key, None)
        subprocess.run(
            [
                "dbus-run-session", "--", "xvfb-run", "-a", sys.executable,
                __file__, "--test-session", str(Path(binary).resolve(strict=True)),
            ],
            env=env,
            check=True,
            timeout=75,
        )


if __name__ == "__main__":
    if len(sys.argv) == 2:
        run_isolated(sys.argv[1])
    elif len(sys.argv) == 3 and sys.argv[1] == "--test-session":
        exercise(sys.argv[2])
    else:
        sys.exit("Usage: python3 tests/linux_atspi.py <path-to-binary>")
