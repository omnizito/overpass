"""Runs ./vi as a separate process and reports how it is going."""

from time import monotonic

from PySide6.QtCore import QObject, QProcess, QProcessEnvironment, QTimer, Signal

from .model import LOGS, PRESETS, ROOT, failure_reason, launch_status, shader_stats, tail

FILES = {"play": "launcher.log", "check": "check.log", "shaders": "prepare-active.log"}
PREPARED = "prepare.log"


class Runner(QObject):
    started = Signal(str)
    # What is happening, and a percentage or None when it is not known.
    progressed = Signal(str, object)
    playing = Signal()
    # The command and why it failed, or an empty string.
    ended = Signal(str, str)

    def __init__(self, state, parent=None):
        super().__init__(parent)
        self.state = state
        self.command = ""
        self.log = LOGS / FILES["play"]
        self.phase = ""
        self.began = 0
        self.process = QProcess(self)
        self.process.setProcessChannelMode(QProcess.MergedChannels)
        self.process.finished.connect(self.finish)
        self.process.errorOccurred.connect(self.fail)
        self.timer = QTimer(self, interval=800)
        self.timer.timeout.connect(self.poll)

    @property
    def active(self):
        return bool(self.command)

    def arguments(self, command, first_uses=False):
        args = [command, "--preset", PRESETS[self.state.preset]]
        if first_uses:
            args.append("--first-uses")
        args += ["--saves", "pengvin" if self.state.shared else "private"]
        for key, value in self.state.overrides.items():
            args += ["--option", f"{key}={value}"]
        return args

    def start(self, command, first_uses=False):
        if self.active:
            return
        env = QProcessEnvironment.systemEnvironment()
        env.insert("VI_GAME", str(self.state.game))
        env.insert("PYTHONUNBUFFERED", "1")
        if not self.state.on("boost"):
            env.insert("VI_POWER", "off")
        log = LOGS / FILES[command]
        try:
            LOGS.mkdir(parents=True, exist_ok=True)
            # Empty it now, so the first poll never reads the previous run.
            log.write_text("")
        except OSError as exc:
            self.ended.emit(command, f"Cannot write to the log folder. {exc}")
            return
        self.log = log
        self.command = command
        self.began = monotonic()
        self.phase = {"play": "Starting game", "check": "Checking build", "shaders": "Preparing shaders"}[command]
        self.process.setProcessEnvironment(env)
        self.process.setWorkingDirectory(str(ROOT))
        self.process.setStandardOutputFile(str(log))
        self.started.emit(command)
        self.progressed.emit(self.phase, None)
        self.timer.start()
        self.process.start(str(ROOT / "vi"), self.arguments(command, first_uses))

    def poll(self):
        percent = None
        if self.command == "play":
            phase, percent = launch_status(tail(self.log, 131072))
            self.phase = phase or self.phase
            if self.phase == "Playing":
                self.timer.stop()
                self.playing.emit()
                return
        elif self.command == "shaders":
            percent = shader_stats(tail(self.log, 16000))[0] or None
        self.progressed.emit(self.phase, percent)

    @property
    def elapsed(self):
        return int(monotonic() - self.began)

    def close(self, reason):
        command, self.command = self.command, ""
        self.timer.stop()
        self.ended.emit(command, reason)

    def fail(self, error):
        if error == QProcess.FailedToStart:
            self.close("Cannot start ./vi. Check that it is executable.")

    def finish(self, code, status):
        if code or status == QProcess.CrashExit:
            self.close(failure_reason(tail(self.log, 131072), code))
            return
        if self.command == "shaders":
            try:
                self.log = self.log.replace(LOGS / PREPARED)
            except OSError as exc:
                self.close(str(exc))
                return
        self.close("")
