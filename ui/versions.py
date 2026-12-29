"""Updates of the local PengVIn build, and the way back. No Qt imports here.

A new release is built and tested beside the one in use. Only then are they swapped, with the old
one kept whole: program, graphics driver and preset files. Saves are backed up and never replaced.
"""

import fcntl
import json
import os
import re
import shutil
import signal
import subprocess
import sys
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path

from . import archive
from .model import PENGVIN_SAVES, PRIVATE_SAVES, ROOT, tail

SHA = re.compile(r"[a-f0-9]{40}")
KEEP = 2  # Earlier versions kept for going back.
LISTED = 30  # Releases remembered from the history, at least.
MARK = "::overpass "


class Failure(Exception):
    """A step failed in a way the user should read."""


class Broken(Failure):
    """The release itself does not work here. Trying it again by itself would only repeat that."""


class Busy(Failure):
    """Another updater is at work."""


def short(commit):
    return commit[:8]


def now():
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds")


def read_json(path):
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError):
        return {}
    return data if isinstance(data, dict) else {}


def parse_history(text):
    """Read what the installer prints: the newest commit, then a record for each release."""
    first, _, rest = text.partition("\n")
    if not SHA.fullmatch(first):
        raise Failure("The update check gave no usable answer.")
    releases = []
    for record in rest.split("\0"):
        fields = record.strip("\n").split("\t", 3)
        if len(fields) == 4 and SHA.fullmatch(fields[0]):
            changes = [line.removeprefix("- ").strip() for line in fields[3].splitlines() if line.strip()]
            releases.append({"commit": fields[0], "date": fields[1], "changes": changes})
    if not releases or releases[0]["commit"] != first:
        releases.insert(0, {"commit": first, "date": "", "changes": []})
    return releases


class Versions:
    def __init__(self, root=ROOT):
        self.root = root
        self.local = root / ".local"
        self.home = self.local / "updates"
        self.kept = self.home / "versions"
        self.source = self.home / "source"
        self.target = self.home / "target"
        self.native = root / "native"
        self.binary = root / "bin/vi-rtx8"
        self.revision = root / "bin/vi-rtx8.revision"
        self.deps = self.local / "deps"
        self.config = self.local / "config"
        from .original import Original  # It needs this module, so not at the top.

        self.original = Original(self)
        self.child = None
        self.stopped = False
        self.swapping = False

    # What is known

    @property
    def state(self):
        return read_json(self.home / "state.json")

    def remember(self, **values):
        state = {k: v for k, v in (self.state | values).items() if v is not None}
        self.home.mkdir(parents=True, exist_ok=True)
        temp = self.home / "state.tmp"
        temp.write_text(json.dumps(state, indent=2) + "\n")
        temp.replace(self.home / "state.json")

    @property
    def current(self):
        text = tail(self.revision, 128).strip()
        return text if SHA.fullmatch(text) else ""

    def earlier(self):
        """Kept versions other than the one in use, the most recently used first."""
        found = []
        for path in self.kept.glob("*/version.json"):
            info = read_json(path)
            if SHA.fullmatch(info.get("commit", "")) and info["commit"] != self.current and info.get("used"):
                if (path.parent / "vi-rtx8").is_file() and (path.parent / "deps").is_dir():
                    found.append(info)
        return sorted(found, key=lambda info: info["used"], reverse=True)

    def newer(self):
        """Known releases that follow the version in use, the newest first."""
        releases = self.state.get("releases", [])
        commits = [release["commit"] for release in releases]
        return releases[: commits.index(self.current)] if self.current in commits else []

    @property
    def released(self):
        """Whether the version in use is one of PengVIn's releases. Only those can be updated."""
        return any(release["commit"] == self.current for release in self.state.get("releases", []))

    def available(self):
        """The newest release after the version in use, or None."""
        return next(iter(self.newer()), None)

    def pending(self):
        """The release that an automatic update would install, or None."""
        state, release = self.state, self.available()
        if release and release["commit"] in (state.get("skipped"), (state.get("failed") or {}).get("commit")):
            return None
        return release

    # Running the steps

    def say(self, stage, percent=None):
        print(MARK + json.dumps({"stage": stage, "percent": percent}), flush=True)

    def run(self, command, why, cwd=None, env=None, capture=False, percent=None, kind=Failure, passing=()):
        """Run a step in its own process group, so that stopping it also stops its children.

        The exit codes in passing are troubles that may be gone next time, like a lost connection.
        """
        if self.stopped and not self.swapping:
            raise KeyboardInterrupt
        self.child = subprocess.Popen(
            [str(part) for part in command],
            cwd=cwd or self.root,
            env=os.environ | (env or {}),
            stdout=subprocess.PIPE if capture else None,
            stderr=subprocess.PIPE if percent else None,
            stdin=subprocess.DEVNULL,
            start_new_session=True,
        )
        out = b""
        if self.stopped:
            self.stop()  # The signal came while the step was starting.
        try:
            if percent:
                self.follow(self.child.stderr, *percent)
            if capture:
                out = self.child.stdout.read()
            code = self.child.wait()
        finally:
            self.child = None
        if self.stopped and not self.swapping:
            raise KeyboardInterrupt
        if code:
            raise (Failure if code in passing else kind)(why)
        return out.decode("utf-8", "replace")

    def follow(self, stream, stage, start, end):
        """Pass cargo's output on, and turn its counter into a percentage."""
        shown, line = None, b""
        while piece := stream.read1(4096):
            for part in re.split(rb"[\r\n]", line + piece)[:-1]:
                text = part.decode("utf-8", "replace")
                if found := re.search(r"Building \[.*?\] (\d+)/(\d+)", text):
                    done, total = map(int, found.groups())
                    value = start + (end - start) * done // max(1, total)
                    if value != shown:
                        shown = value
                        self.say(stage, value)
                elif text.strip():
                    print(text, flush=True)
            line = re.split(rb"[\r\n]", line + piece)[-1]

    def stop(self, *_):
        """Stop a build at once. A swap in progress finishes first."""
        self.stopped = True
        if self.child and not self.swapping:
            try:
                os.killpg(self.child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass

    @contextmanager
    def lock(self, path, busy, kind=Failure):
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("a") as handle:
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise kind(busy) from None
            yield

    # Finding a release

    def check(self):
        """Ask PengVIn's own installer for the newest signed release. It installs nothing here."""
        self.say("Checking for a new PengVIn")
        text = self.run(
            ["timeout", "240", "bash", self.native / "install.sh", "--check", "--unstable", "--refresh", "--history"],
            "Could not check for updates. Look at your connection and try again.",
            env={"XDG_DATA_HOME": str(self.home / "data")},
            capture=True,
        )
        releases = parse_history(text)
        wanted = {self.current, *(info["commit"] for info in self.earlier())}
        last = max((i for i, release in enumerate(releases) if release["commit"] in wanted), default=0)
        self.remember(checked=now(), releases=releases[: max(LISTED, last + 1)], error=None)

    def fetch(self, commit):
        """Bring in a commit whose signature the installer has verified."""
        git = ["git", "-C", self.native]
        have = [*git, "cat-file", "-e", commit + "^{commit}"]
        if subprocess.run(have, stderr=subprocess.DEVNULL, check=False).returncode == 0:
            return
        radicle = Path(os.environ.get("RAD_HOME", Path.home() / ".radicle")) / "storage/z2K8fticzSEZb5PF9YDFk2GHY3V3b"
        for store in (self.home / "data/PengVIn/mirrors/radicle", radicle):
            if store.is_dir() and subprocess.run(
                [*git, "-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", "--no-write-fetch-head", store, commit],
                check=False,
            ).returncode == 0:
                return
        raise Failure("The new PengVIn could not be downloaded.")

    def changes(self):
        """This project's changes to PengVIn, new files included. The checkout stays as it is."""
        index = self.home / "index"
        env = {"GIT_INDEX_FILE": str(index)}
        git = ["git", "-C", self.native]
        why = "This project's changes to PengVIn could not be read."
        try:
            self.run([*git, "read-tree", "HEAD"], why, env=env)
            self.run([*git, "add", "-A"], why, env=env)
            return self.run([*git, "diff", "--cached", "--binary", "HEAD"], why, env=env, capture=True)
        finally:
            index.unlink(missing_ok=True)

    # Building it beside the version in use

    @staticmethod
    def jobs():
        """Stay out of the way: about 2 GB of free memory for each build job."""
        free = int(re.search(r"MemAvailable:\s+(\d+)", Path("/proc/meminfo").read_text())[1]) // 2**21
        return str(max(1, min(4, free)))

    def build(self, release):
        commit = release["commit"]
        folder = self.kept / commit[:12]
        if (folder / "vi-rtx8").is_file():
            return folder
        name = short(commit)
        self.say(f"Downloading PengVIn {name}")
        self.fetch(commit)
        patch = self.home / "changes.patch"
        patch.write_text(self.changes())
        git = ["git", "-C", self.source]
        if not (self.source / ".git").exists():
            self.run(["git", "-C", self.native, "worktree", "prune"], "Could not prepare the source folder.")
            self.run(
                ["git", "-C", self.native, "worktree", "add", "-q", "--detach", self.source, commit],
                "Could not prepare the source folder.",
            )
        self.run([*git, "reset", "-q", "--hard", commit], "Could not prepare the source folder.")
        self.run([*git, "clean", "-qfd"], "Could not prepare the source folder.")
        if patch.stat().st_size:
            self.run(
                [*git, "apply", "--3way", "--whitespace=nowarn", patch],
                f"PengVIn {name} conflicts with this project's changes, so it needs work by hand.",
                kind=Broken,
            )
        cargo = {
            "CARGO_TARGET_DIR": str(self.target),
            "CARGO_TERM_PROGRESS_WHEN": "always",
            "CARGO_TERM_PROGRESS_WIDTH": "100",
            "PATH": f"{Path.home() / '.cargo/bin'}:{os.environ.get('PATH', '')}",
        }
        quiet = ["nice", "-n", "19", "ionice", "-c", "3", "cargo"]
        self.run(
            [*quiet, "fetch", "--locked", "--target", "x86_64-unknown-linux-gnu"],
            "Could not download what the build needs. Check your connection.",
            cwd=self.source,
            env=cargo,
        )
        flags = ["--locked", "--offline", "--release", "-j", self.jobs()]
        self.say(f"Building PengVIn {name}", 0)
        self.run(
            [*quiet, "build", *flags, "-p", "pengvin", "--no-default-features"],
            f"PengVIn {name} did not build.",
            cwd=self.source,
            env=cargo,
            percent=(f"Building PengVIn {name}", 0, 80),
            kind=Broken,
        )
        for index, tests in enumerate((["--test", "rtx8"], ["--lib", "mips::"])):
            self.run(
                [*quiet, "test", *flags, "-p", "pengvin-game", *tests],
                f"PengVIn {name} failed its tests.",
                cwd=self.source,
                env=cargo,
                percent=(f"Testing PengVIn {name}", 80 + 10 * index, 90 + 10 * index),
                kind=Broken,
            )
        staging = self.home / "staged"
        shutil.rmtree(staging, ignore_errors=True)
        staging.mkdir(parents=True)
        self.run(
            ["strip", "--strip-debug", self.target / "release/pengvin", "-o", staging / "vi-rtx8"],
            "The new program could not be saved.",
        )
        (staging / "vi-rtx8").chmod(0o755)
        shutil.copyfile(patch, staging / "changes.patch")
        self.write_info(staging, release)
        self.check_game(staging / "vi-rtx8", name)
        self.kept.mkdir(parents=True, exist_ok=True)
        shutil.rmtree(folder, ignore_errors=True)
        staging.rename(folder)
        return folder

    def check_game(self, binary, name):
        self.say(f"Checking PengVIn {name} with the game")
        with self.game_lock():
            pass  # A running game would look like a failed check.
        self.run(
            [self.root / "vi", "check"],
            f"PengVIn {name} did not pass the check with your game files.",
            env={"VI_CORE": str(binary)},
            kind=Broken,
        )

    @staticmethod
    def write_info(folder, release, **more):
        info = {key: release.get(key) for key in ("commit", "date", "changes")} | more
        (folder / "version.json").write_text(json.dumps(info, indent=2) + "\n")

    # Swapping versions

    def copy(self, source, target):
        """A copy that shares disk space where the file system can."""
        self.run(["cp", "-a", "--reflink=auto", "--", source, target], "A version could not be copied. Check the free space.")

    def presets(self, folder):
        return sorted(folder.glob("*.toml"))

    def details(self, commit):
        found = (release for release in self.state.get("releases", []) if release["commit"] == commit)
        return next(found, {"commit": commit})

    def keep_current(self):
        """Keep the version in use whole, so that going back brings all of it."""
        if not self.current:
            raise Failure("The version in use is unknown, so it could not be kept. Rebuild it with ./build.sh.")
        folder = self.kept / self.current[:12]
        folder.mkdir(parents=True, exist_ok=True)
        self.copy(self.binary, folder / "vi-rtx8.new")
        (folder / "vi-rtx8.new").replace(folder / "vi-rtx8")
        shutil.rmtree(folder / "deps.new", ignore_errors=True)
        self.copy(self.deps, folder / "deps.new")
        shutil.rmtree(folder / "deps", ignore_errors=True)
        (folder / "deps.new").rename(folder / "deps")
        shutil.rmtree(folder / "config", ignore_errors=True)
        (folder / "config").mkdir()
        for path in self.presets(self.config):
            shutil.copy2(path, folder / "config" / path.name)
        info = read_json(folder / "version.json") or self.details(self.current)
        self.write_info(folder, info | {"commit": self.current}, used=now())
        return folder

    def put(self, folder, commit, whole):
        """Make a kept version the one in use. A whole one brings its driver and preset files."""
        if whole:
            fresh, old = self.local / "deps.new", self.local / "deps.old"
            shutil.rmtree(fresh, ignore_errors=True)
            shutil.rmtree(old, ignore_errors=True)
            self.copy(folder / "deps", fresh)
            if self.deps.exists():
                self.deps.rename(old)
            fresh.rename(self.deps)
            shutil.rmtree(old, ignore_errors=True)
            for path in self.presets(folder / "config"):
                shutil.copy2(path, self.config / path.name)
        temp = self.binary.with_name("vi-rtx8.new")
        self.copy(folder / "vi-rtx8", temp)
        temp.replace(self.binary)
        note = self.revision.with_name("revision.new")
        note.write_text(commit + "\n")
        note.replace(self.revision)

    @contextmanager
    def swap(self):
        """Once begun, it ends with a working version: the new one, or after any failure the old one."""
        if self.stopped:
            raise KeyboardInterrupt
        self.swapping = True
        try:
            yield
            self.remember(unfinished=None)
        except BaseException:
            self.recover()
            self.original.recover()
            raise
        finally:
            self.swapping = False

    def exchange(self, folder, commit, whole):
        with self.game_lock():
            old = self.current
            self.back_up_saves()
            self.keep_current()
            # From here until it is cleared, even a power cut leads back to the old version.
            self.remember(unfinished=old)
            self.put(folder, commit, whole)

    def recover(self):
        """Undo a swap that did not finish."""
        back = self.state.get("unfinished")
        if not back:
            return
        outer, self.swapping = self.swapping, True
        try:
            self.say(f"Restoring PengVIn {short(back)}")
            with self.game_lock():
                self.put(self.kept / back[:12], back, True)
            self.remember(unfinished=None)
        finally:
            self.swapping = outer

    def game_lock(self):
        return self.lock(self.local / "session.lock", "The game or a task is using this version. Try again after it.")

    def back_up_saves(self):
        for place, name in ((PRIVATE_SAVES, "private"), (PENGVIN_SAVES, "pengvin")):
            archive.back_up(place, f"{name}-before-update", self.local / "backups")

    def install(self, release):
        old, new = self.current, release["commit"]
        name = short(new)
        try:
            folder = self.build(release)
            with self.swap():
                self.say(f"Installing PengVIn {name}")
                self.exchange(folder, new, False)
                self.say(f"Preparing the graphics driver for PengVIn {name}")
                why = f"The graphics driver for PengVIn {name} could not be prepared."
                self.run([self.root / "vi", "setup"], why, kind=Broken)
                self.check_game(self.binary, name)
        except Broken as failure:
            self.remember(failed={"commit": new, "text": str(failure), "when": now()})
            raise
        self.done("updated", old, new)
        self.prune()

    def revert(self, commit=""):
        """Change to a kept version. One that is left behind stays out of automatic updates."""
        info = next((item for item in self.earlier() if not commit or item["commit"] == commit), None)
        if not info:
            raise Failure("There is no earlier version to go back to.")
        old, to = self.current, info["commit"]
        forward = any(release["commit"] == to for release in self.newer())
        self.say(f"{'Returning' if forward else 'Going back'} to PengVIn {short(to)}")
        with self.swap():
            self.exchange(self.kept / to[:12], to, True)
        self.done("updated" if forward else "reverted", old, to)

    def done(self, kind, old, new):
        skipped = None
        if kind == "reverted":
            # The newest known release, which may be later than the one left behind.
            skipped = (self.available() or {"commit": old})["commit"]
        event = {"kind": kind, "from": old, "to": new, "when": now()}
        self.remember(event=event, skipped=skipped, failed=None, error=None)

    def prune(self):
        """Remove old versions, and builds that a later release overtook before they were used."""
        keep = {self.current[:12], *(info["commit"][:12] for info in self.earlier()[:KEEP])}
        for folder in self.kept.iterdir():
            if folder.name not in keep:
                shutil.rmtree(folder, ignore_errors=True)

    def command(self, name, commit=""):
        with self.lock(self.home / "lock", "Another update is running.", Busy):
            self.recover()
            if self.original.folder:
                self.original.recover()
            if name == "original-revert":
                self.original.revert(commit)
            elif name == "original":
                self.check()
                self.original.note()
                target = self.original.pending() or self.original.behind()
                if not target:
                    raise Failure("The separate PengVIn already has the version Overpass uses, or a newer one.")
                self.original.sync(target)
            elif name == "revert":
                self.revert(commit)
            elif name == "keep":
                with self.game_lock():
                    self.keep_current()
            else:
                if name != "install" or not self.available():
                    self.check()
                self.original.note()
                # Asked for by name, a release that was left behind or failed counts too.
                release = {"auto": self.pending, "install": self.available}.get(name, lambda: None)()
                if release:
                    self.install(release)
                # The separate PengVIn follows, once the release has proved itself here.
                if name in ("auto", "install") and (target := self.original.pending()):
                    self.original.sync(target)


def main(arguments, versions=None):
    versions = versions or Versions()
    signal.signal(signal.SIGTERM, versions.stop)
    signal.signal(signal.SIGINT, versions.stop)
    name = arguments[0] if arguments else "check"
    if name not in ("check", "auto", "install", "revert", "keep", "original", "original-revert"):
        print("Usage: ./update [check | install | auto | revert [COMMIT] | keep | original | original-revert [COMMIT]]", file=sys.stderr)
        return 2
    try:
        versions.command(name, *arguments[1:2])
    except KeyboardInterrupt:
        print("Stopped. The build continues from here next time.")
        return 130
    except Busy as failure:
        print(failure, file=sys.stderr)
        return 1
    except (Failure, OSError) as failure:
        versions.remember(error={"text": str(failure), "when": now()})
        print(failure, file=sys.stderr)
        return 1
    print(f"In use: PengVIn {short(versions.current)}.")
    if release := versions.available():
        print(f"Available: PengVIn {short(release['commit'])}. Install it with ./update install.")
    elif not versions.released:
        print("It is not one of PengVIn's releases, so it cannot be updated automatically.")
    else:
        print("Up to date.")
    if versions.original.current:
        print(f"Separate PengVIn: {short(versions.original.current)}.")
    if kept := versions.earlier():
        print("Kept: " + ", ".join(short(info["commit"]) for info in kept) + ". Change with ./update revert COMMIT.")
    return 0
