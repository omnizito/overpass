"""The separately installed PengVIn: it follows Overpass, and has its own way back. No Qt imports here.

Its own updater does the work, after the same release has passed in Overpass. Beforehand the whole
version is kept: program, graphics driver and settings. Going back needs no building.
"""

import os
import re
import shutil
from pathlib import Path

from .model import tail
from .versions import KEEP, Broken, Busy, Failure, now, read_json, short

PLAYING = {"run", "benchmark", "measure", "experiments"}
FOLDER = re.compile(r"[a-f0-9]{12}-[a-f0-9]+")


class Original:
    def __init__(self, versions, home=None):
        self.versions = versions
        self.home = home or Path.home()
        self.data = self.home / ".local/share/PengVIn"
        self.config = self.home / ".config/PengVIn/config.toml"
        self.kept = versions.home / "original"

    # What is known

    @property
    def folder(self):
        """The folder of the installed version, or None without an installation."""
        try:
            folder = (self.data / "current").resolve(strict=True)
        except OSError:
            return None
        good = folder.parent == (self.data / "versions").resolve() and FOLDER.fullmatch(folder.name)
        return folder if good and (folder / "pengvin").is_file() else None

    @property
    def current(self):
        folder = self.folder
        if not folder:
            return ""
        words = tail(folder / "channel", 128).split()
        full = words[-1] if words else ""
        if re.fullmatch(r"[a-f0-9]{40}", full) and full.startswith(folder.name[:12]):
            return full
        found = (r["commit"] for r in self.versions.state.get("releases", []) if r["commit"].startswith(folder.name[:12]))
        return next(found, folder.name[:12])

    @property
    def state(self):
        return self.versions.state.get("original") or {}

    def remember(self, **values):
        self.versions.remember(original={k: v for k, v in (self.state | values).items() if v is not None})

    def processes(self):
        """The command of each running program of this installation."""
        versions = str((self.data / "versions").resolve()) + "/"
        found = []
        for process in Path("/proc").glob("[0-9]*"):
            try:
                if os.readlink(process / "exe").startswith(versions):
                    words = (process / "cmdline").read_bytes().split(b"\0")
                    found.append(words[1].decode("utf-8", "replace") if len(words) > 1 else "")
            except OSError:
                continue
        return found

    @property
    def playing(self):
        return any(command in PLAYING for command in self.processes())

    def earlier(self):
        """Kept versions other than the installed one, the most recently used first."""
        found = []
        for path in self.kept.glob("*/version.json"):
            info = read_json(path)
            if info.get("commit") and info.get("used") and info["commit"] != self.current:
                if FOLDER.fullmatch(info.get("program", "")) and (path.parent / "program/pengvin").is_file():
                    found.append(info)
        return sorted(found, key=lambda info: info["used"], reverse=True)

    def back(self):
        """The version that going back would bring. Versions after the installed one do not count."""
        commits = [release["commit"] for release in self.versions.state.get("releases", [])]
        newer = commits[: commits.index(self.current)] if self.current in commits else []
        return next((info for info in self.earlier() if info["commit"] not in newer), None)

    def behind(self):
        """The version Overpass uses, when it follows the installed one. Otherwise an empty string.

        PengVIn's updater always takes the newest release. While Overpass has not accepted that one,
        there is nothing safe to install.
        """
        if self.versions.available():
            return ""
        target, current = self.versions.current, self.current
        commits = [release["commit"] for release in self.versions.state.get("releases", [])]
        if not current or target not in commits or target == current:
            return ""
        # An installed version older than the known history also comes before it.
        later = current not in commits or commits.index(target) < commits.index(current)
        return target if later else ""

    def pending(self):
        """What an automatic update would install, or an empty string."""
        target, state = self.behind(), self.state
        if state.get("preparing") and state["preparing"] == self.current:
            return self.current  # Installed, but stopped before its driver was ready.
        return "" if target in (state.get("skipped"), (state.get("failed") or {}).get("commit")) else target

    # Keeping and restoring

    def keep(self):
        """Keep the installed version whole."""
        source, commit = self.folder, self.current
        fresh = self.kept / "new"
        shutil.rmtree(fresh, ignore_errors=True)
        fresh.mkdir(parents=True)
        self.versions.copy(source, fresh / "program")
        if (self.data / "deps").is_dir():
            self.versions.copy(self.data / "deps", fresh / "deps")
        if self.config.is_file():
            shutil.copy2(self.config, fresh / "config.toml")
        self.versions.write_info(fresh, self.versions.details(commit), program=source.name, used=now())
        target = self.kept / commit[:12]
        shutil.rmtree(target, ignore_errors=True)
        fresh.rename(target)
        for info in self.earlier()[KEEP:]:
            shutil.rmtree(self.kept / info["commit"][:12], ignore_errors=True)

    def note(self):
        """Keep a version that arrived through PengVIn's own window, so that it has a way back too."""
        if not self.folder or self.playing or self.state.get("preparing"):
            return
        if not (self.kept / self.current[:12] / "version.json").is_file():
            try:
                with self.update_lock():
                    self.keep()
            except Busy:
                pass

    def put(self, commit):
        """Make a kept version the installed one, with its driver and settings."""
        kept = self.kept / commit[:12]
        name = read_json(kept / "version.json").get("program", "")
        if not FOLDER.fullmatch(name) or not (kept / "program/pengvin").is_file():
            raise Failure("The kept version of the separate PengVIn is incomplete.")
        program = self.data / "versions" / name
        if not (program / "pengvin").is_file():
            fresh = self.data / "versions/.overpass"
            shutil.rmtree(fresh, ignore_errors=True)
            self.versions.copy(kept / "program", fresh)
            shutil.rmtree(program, ignore_errors=True)
            fresh.rename(program)
        if (kept / "deps").is_dir():
            deps, fresh, old = self.data / "deps", self.data / ".deps.new", self.data / ".deps.old"
            for folder in (fresh, old):
                shutil.rmtree(folder, ignore_errors=True)
            self.versions.copy(kept / "deps", fresh)
            if deps.exists():
                deps.rename(old)
            fresh.rename(deps)
            shutil.rmtree(old, ignore_errors=True)
        if (kept / "config.toml").is_file():
            temp = self.config.with_name("config.toml.overpass")
            shutil.copy2(kept / "config.toml", temp)
            temp.replace(self.config)
        link = self.data / ".current.overpass"
        link.unlink(missing_ok=True)
        link.symlink_to(Path("versions") / name)
        link.replace(self.data / "current")

    def recover(self):
        """Undo a change that did not finish."""
        back = self.state.get("unfinished")
        if not back:
            return
        versions = self.versions
        outer, versions.swapping = versions.swapping, True
        try:
            versions.say(f"Restoring the separate PengVIn {short(back)}")
            self.wait_for_game()
            with self.update_lock():
                self.put(back)
            self.remember(unfinished=None, preparing=None)
        finally:
            versions.swapping = outer

    def update_lock(self):
        """PengVIn's own lock for its updates."""
        return self.versions.lock(self.data / "update.lock", "The separate PengVIn is updating itself. Try again later.", Busy)

    def wait_for_game(self):
        if self.playing:
            raise Failure("The separate PengVIn is running the game. Try again after it.")

    # Changing versions

    def sync(self, target):
        """Bring the installed PengVIn to the version that already works in Overpass."""
        versions, old = self.versions, self.current
        name = short(target)
        self.wait_for_game()
        try:
            if old != target:
                versions.say(f"Keeping the separate PengVIn {short(old)}")
                with self.update_lock():
                    versions.back_up_saves()
                    self.keep()
                self.remember(preparing=target, came=old)
                self.update(name)
                if self.current != target:
                    raise Broken(f"The separate PengVIn did not change to {name}. Check its update channel.")
            came = self.state.get("came")
            with versions.swap():
                self.wait_for_game()
                # From here until it is cleared, even a power cut leads back to the old version.
                self.remember(unfinished=came)
                versions.say(f"Preparing the graphics driver for the separate PengVIn {name}")
                why = f"The graphics driver for the separate PengVIn {name} could not be prepared."
                versions.run([self.data / "current/pengvin", "setup"], why, kind=Broken)
                self.remember(unfinished=None)
        except Broken as failure:
            self.remember(failed={"commit": target, "text": str(failure), "when": now()}, preparing=None)
            raise
        self.done("updated", came, target)

    def update(self, name):
        """Run PengVIn's own updater. It builds first, and changes versions in a single step."""
        stage = f"Building the separate PengVIn {name}"
        self.versions.say(stage, 0)
        self.versions.run(
            ["nice", "-n", "19", "ionice", "-c", "3", self.data / "current/pengvin", "update"],
            f"The separate PengVIn could not be updated to {name}.",
            env={
                "CARGO_BUILD_JOBS": self.versions.jobs(),
                "CARGO_TERM_PROGRESS_WHEN": "always",
                "CARGO_TERM_PROGRESS_WIDTH": "100",
            },
            percent=(stage, 0, 100),
            kind=Broken,
            passing=(14, 20),  # Another update is running, or no connection.
        )

    def revert(self, commit=""):
        info = next((item for item in self.earlier() if commit and item["commit"] == commit), None)
        if info := info or (None if commit else self.back()):
            commit = info["commit"]
        else:
            raise Failure("The separate PengVIn has no earlier version to go back to.")
        if self.processes():
            raise Failure("Close the separate PengVIn first, then go back.")
        versions, old = self.versions, self.current
        versions.say(f"Going back to {short(commit)} in the separate PengVIn")
        with versions.swap():
            with self.update_lock():
                versions.back_up_saves()
                self.keep()
                self.remember(unfinished=old)
                self.put(commit)
            self.remember(unfinished=None)
        self.done("reverted", old, commit)

    def done(self, kind, old, new):
        skipped = None
        if kind == "reverted":
            # Automatic updates wait until Overpass has something newer than this.
            skipped = self.behind() or old
        event = {"kind": kind, "from": old, "to": new, "when": now()}
        self.remember(event=event, skipped=skipped, failed=None, preparing=None, came=None)
