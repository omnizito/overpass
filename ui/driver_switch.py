"""Use PengVIn's driver switch with a terminal for confirmation and sudo."""

import os
import shutil
import subprocess
from pathlib import Path

from PySide6.QtCore import QProcess

from .dialogs import Dialog
from .model import LOCAL, ROOT
from .system import DRIVERS, card, driver_name
from .widgets import button, label, row


def terminal_command(target):
    runtime = ROOT / "bin/vi-rtx8"
    if not runtime.is_file() or not os.access(runtime, os.X_OK):
        raise RuntimeError("The native executable is missing. Build it with ./build.sh.")
    flock = shutil.which("flock")
    if flock is None:
        raise RuntimeError("Driver switching needs flock from util-linux.")
    command = [flock, "--nonblock", "--verbose", str(LOCAL / "session.lock"), str(runtime), "driver", target]
    if target == "nouveau":
        deps = Path(os.getenv("VI_DEPS", LOCAL / "deps")).resolve()
        command.extend(["--patched", "--set", f"paths.deps={deps}"])
    for name, args in (
        ("konsole", ["--separate", "--hold", "-e"]),
        ("kitty", ["--hold"]),
        ("alacritty", ["--hold", "-e"]),
        ("xterm", ["-hold", "-e"]),
    ):
        if executable := shutil.which(name):
            return executable, args + command
    raise RuntimeError("Install Konsole, Kitty, Alacritty or xterm to confirm the switch in a terminal.")


def switch_pending():
    try:
        return subprocess.run(
            ["systemctl", "is-active", "--quiet", "pengvin-driver.service"], check=False, timeout=1
        ).returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False


class DriverDialog(Dialog):
    def __init__(self, app):
        super().__init__(app, "Switch GPU driver", 560, 300)
        current = driver_name(card())
        pending = switch_pending()
        self.body.addWidget(label("Switch GPU driver", "h2"))
        self.body.addWidget(label(f"Active driver: {DRIVERS.get(current, 'none found')}", "strong"))
        self.body.addWidget(
            label(
                "Save your work first. Switching closes programs that use the GPU and may log you out. "
                "A terminal opens to confirm the switch and ask for your password.",
                wrap=True,
            )
        )
        self.body.addWidget(
            label(
                "A driver switch is waiting to be kept or undone."
                if pending
                else "After switching to Nouveau, sign back in within three minutes to keep it.",
                "warn" if pending else "note",
                True,
            )
        )
        self.status = label("", "warn", True)
        self.body.addWidget(self.status)
        self.body.addStretch()
        choices = [button("Close", self.reject), None]
        if pending:
            choices.append(button("Keep Nouveau", lambda: self.start("keep")))
            choices.append(button("Undo the switch", lambda: self.start("nvidia")))
        elif current == "nvidia":
            choices.append(button("Switch to Nouveau", lambda: self.start("nouveau")))
        elif current == "nouveau":
            choices.append(button("Switch to NVIDIA", lambda: self.start("nvidia")))
        self.body.addLayout(row(*choices))

    def start(self, target):
        if self.app.runner.active:
            self.status.setText("Close the game or wait for the current task to finish.")
            return
        try:
            executable, args = terminal_command(target)
            LOCAL.mkdir(exist_ok=True)
            started, _ = QProcess.startDetached(executable, args, str(ROOT))
            if not started:
                raise RuntimeError("Could not open the terminal.")
        except (OSError, RuntimeError) as error:
            self.status.setText(str(error))
            return
        self.app.message("The driver switch continues in the terminal.")
        self.accept()
