"""The updater on a small project of its own, with stand-ins for the installer, cargo and ./vi."""

import contextlib
import fcntl
import io
import os
import signal
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from ui import versions
from ui.original import Original
from ui.versions import Versions, main

INSTALL = """#!/bin/bash
cd "$(dirname "$0")"
[ -e ../offline ] && exit 20
git rev-parse releases
git log -z --first-parent --format='%H%x09%cs%x09%s%x09%B' releases --
"""
CARGO = """#!/bin/bash
echo "$1" >> "$PROJECT/cargo.log"
[ "$1" = build ] && [ -e "$PROJECT/fail-build" ] && exit 101
[ "$1" = test ] && [ -e "$PROJECT/fail-test" ] && exit 101
[ "$1" = build ] && [ -e "$PROJECT/slow" ] && { touch "$PROJECT/building"; sleep 30; }
printf 'Building [=> ] 1/2: x\\r' >&2
mkdir -p "$CARGO_TARGET_DIR/release"
cat program ours > "$CARGO_TARGET_DIR/release/pengvin"
"""
VI = """#!/bin/bash
cd "$(dirname "$0")"
echo "$1 ${VI_CORE:+new}" >> vi.log
[ "$1" = check ] && [ -e fail-check ] && exit 1
[ "$1" = setup ] || exit 0
[ -e stop ] && kill -TERM $PPID
echo "driver of $(head -1 bin/vi-rtx8)" > .local/deps/driver
echo "changed by setup" > .local/config/rtx8.toml
[ ! -e fail-setup ]
"""


class VersionTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "a project"
        for folder in ("native", "bin", "tools", "home", "saves/saves", ".local/deps", ".local/config"):
            (self.root / folder).mkdir(parents=True)
        for path, text in (("native/install.sh", INSTALL), ("tools/cargo", CARGO), ("vi", VI)):
            self.write(path, text).chmod(0o755)
        self.write("tools/strip", '#!/bin/sh\ncp "$2" "$4"\n').chmod(0o755)
        self.write("saves/saves/SARC1", "progress")
        environment = {
            "HOME": str(self.root / "home"),
            "PATH": f"{self.root / 'tools'}:{os.environ['PATH']}",
            "PROJECT": str(self.root),
            "RAD_HOME": str(self.root / "none"),
            **{f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")},
        }
        for target in (
            patch.dict(os.environ, environment),
            patch.object(versions, "PENGVIN_SAVES", self.root / "saves"),
            patch.object(versions, "PRIVATE_SAVES", self.root / "none"),
        ):
            target.start()
            self.addCleanup(target.stop)
        for number in (signal.SIGTERM, signal.SIGINT):
            self.addCleanup(signal.signal, number, signal.getsignal(number))
        self.git("init", "-q", "-b", "ours")
        self.first = self.release("one")
        self.git("checkout", "-q", self.first)
        # This project's changes: a new file that git does not know yet.
        self.write("native/ours", "our change\n")
        self.write("bin/vi-rtx8", "one\nour change\n")
        self.write("bin/vi-rtx8.revision", self.first + "\n")
        self.write(".local/deps/driver", "driver of one\n")
        self.write(".local/config/rtx8.toml", "settings of one\n")

    def write(self, path, text):
        (self.root / path).write_text(text)
        return self.root / path

    def git(self, *arguments):
        command = ["git", "-C", self.root / "native", *arguments]
        return subprocess.run(command, check=True, capture_output=True, text=True).stdout.strip()

    def release(self, name, **files):
        """Add a release to its own branch, as PengVIn would."""
        here = self.git("rev-parse", "HEAD") if (self.root / "native/program").exists() else None
        ours = self.root / "native/ours"
        kept = ours.read_text() if ours.exists() else None
        ours.unlink(missing_ok=True)
        if here:
            self.git("checkout", "-q", "releases")
        for file, text in ({"program": name + "\n"} | files).items():
            self.write(f"native/{file}", text)
        self.git("add", "program", "install.sh", *files)
        self.git("commit", "-q", "-m", f"Release {name}\n\n- Better {name}.")
        commit = self.git("rev-parse", "HEAD")
        self.git("branch", "-f", "releases") if not here else None
        if here:
            self.git("checkout", "-q", here)
        if kept:
            ours.write_text(kept)
        return commit

    def update(self, *arguments, code=0):
        self.versions = Versions(self.root)
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            self.assertEqual(main(arguments, self.versions), code, out.getvalue())
        return out.getvalue()

    def in_use(self):
        """Program, driver and settings, which must always belong together."""
        self.assertFalse(self.versions.state.get("unfinished"))
        name = (self.root / "bin/vi-rtx8").read_text().split()[0]
        self.assertEqual((self.root / ".local/deps/driver").read_text(), f"driver of {name}\n")
        return name, self.versions.current

    def calls(self, name):
        path = self.root / name
        return path.read_text().splitlines() if path.exists() else []

    def separate(self, commit, name):
        """A separately installed PengVIn, whose own updater takes the newest release."""
        script = """#!/bin/bash
cd "$PROJECT/home/.local/share/PengVIn"
echo "$1" >> "$PROJECT/original.log"
[ "$1" = setup ] && { echo "driver of $(sed -n 2p current/pengvin)" > deps/driver; [ ! -e "$PROJECT/fail-original" ]; exit; }
[ -e "$PROJECT/busy-original" ] && exit 20
commit=$(git -C "$PROJECT/native" rev-parse releases)
to=versions/${commit:0:12}-abc
mkdir -p $to
{ echo '#!/bin/bash'; echo "# $(git -C "$PROJECT/native" show releases:program)"; tail -n +3 current/pengvin; } > $to/pengvin
chmod +x $to/pengvin
echo "unstable $commit" > $to/channel
echo "settings after" > "$PROJECT/home/.config/PengVIn/config.toml"
# Like PengVIn, remove everything but the previous version.
for old in versions/*; do [ $old = $to ] || [ $old = "$(readlink current)" ] || rm -r $old; done
ln -sfT $to current
"""
        data = self.root / "home/.local/share/PengVIn"
        folder = data / f"versions/{commit[:12]}-abc"
        for path in (folder, data / "deps", self.root / "home/.config/PengVIn"):
            path.mkdir(parents=True)
        first, rest = script.split("\n", 1)
        (folder / "pengvin").write_text(f"{first}\n# {name}\n{rest}")
        (folder / "pengvin").chmod(0o755)
        (folder / "channel").write_text(f"unstable {commit}\n")
        (data / "deps/driver").write_text(f"driver of # {name}\n")
        (self.root / "home/.config/PengVIn/config.toml").write_text("settings before")
        (data / "current").symlink_to(f"versions/{commit[:12]}-abc")

    def installed(self):
        """The separate version, whose program and driver must also belong together."""
        data = self.root / "home/.local/share/PengVIn"
        name = (data / "current/pengvin").read_text().splitlines()[1]
        self.assertEqual((data / "deps/driver").read_text(), f"driver of {name}\n")
        self.assertFalse(self.versions.original.state.get("unfinished"))
        return name.removeprefix("# "), self.versions.original.current

    def test_the_separate_version_follows(self):
        self.separate(self.first, "one")
        second = self.release("two")
        self.update("auto")
        self.assertEqual(self.in_use(), ("two", second))
        self.assertEqual(self.installed(), ("two", second))
        self.assertEqual(self.calls("original.log"), ["update", "setup"])
        self.update("original-revert")
        self.assertEqual(self.installed(), ("one", self.first))
        self.assertEqual((self.root / "home/.config/PengVIn/config.toml").read_text(), "settings before")
        self.assertEqual(self.in_use(), ("two", second), "Each goes back by itself")
        self.update("auto")
        self.assertEqual(self.installed(), ("one", self.first))
        third = self.release("three")
        self.update("auto")
        self.assertEqual(self.installed(), ("three", third))
        self.update("original-revert")
        self.assertEqual(self.installed(), ("one", self.first))
        self.update("original")
        self.assertEqual(self.installed(), ("three", third))

    def test_the_separate_version_catches_up(self):
        second = self.release("two")
        self.update("auto")
        self.separate(self.first, "one")
        self.update("auto")
        self.assertEqual(self.installed(), ("two", second))

    def test_a_release_that_fails_here_never_reaches_the_other(self):
        self.separate(self.first, "one")
        self.release("two")
        self.write("fail-test", "")
        self.update("auto", code=1)
        self.update("auto")
        self.update("original", code=1)
        self.assertEqual(self.installed(), ("one", self.first))
        self.assertEqual(self.calls("original.log"), [])

    def test_failed_driver_restores_the_separate_version(self):
        self.separate(self.first, "one")
        second = self.release("two")
        self.write("fail-original", "")
        self.update("auto", code=1)
        self.assertEqual(self.in_use(), ("two", second))
        self.assertEqual(self.installed(), ("one", self.first))
        calls = self.calls("original.log")
        self.update("auto")
        self.assertEqual(self.calls("original.log"), calls, "It tried a broken release again by itself")
        (self.root / "fail-original").unlink()
        self.update("original")
        self.assertEqual(self.installed(), ("two", second))

    def test_lost_connection_is_tried_again(self):
        self.separate(self.first, "one")
        second = self.release("two")
        self.write("busy-original", "")
        self.update("auto", code=1)
        (self.root / "busy-original").unlink()
        self.update("auto")
        self.assertEqual(self.installed(), ("two", second))

    def test_stopping_before_the_separate_driver_is_ready(self):
        self.separate(self.first, "one")
        second = self.release("two")
        real = Original.update

        def stopped(original, name):
            real(original, name)
            raise KeyboardInterrupt

        with patch.object(Original, "update", stopped):
            self.update("auto", code=130)
        self.update("auto")
        self.assertEqual(self.installed(), ("two", second))
        self.assertEqual(self.calls("original.log"), ["update", "setup"])
        self.update("original-revert")
        self.assertEqual(self.installed(), ("one", self.first))

    def test_the_separate_version_is_left_alone_while_open(self):
        self.separate(self.first, "one")
        second = self.release("two")
        with patch.object(Original, "processes", lambda _: ["gui", "run"]):
            self.update("auto", code=1)
            self.assertEqual(self.installed(), ("one", self.first))
        self.update("auto")
        with patch.object(Original, "processes", lambda _: ["gui"]):
            self.assertIn("Close the separate PengVIn first", self.update("original-revert", code=1))
        self.assertEqual(self.installed(), ("two", second))

    def test_updating_the_separate_version_in_its_own_window(self):
        self.separate(self.first, "one")
        self.update("auto")
        second = self.release("two")
        for command in ("update", "setup"):
            program = self.root / "home/.local/share/PengVIn/current/pengvin"
            subprocess.run([program, command], check=True)
        self.update("auto")
        self.assertEqual(self.installed(), ("two", second))
        self.update("original-revert")
        self.assertEqual(self.installed(), ("one", self.first))

    def test_nothing_new(self):
        self.assertIn("Up to date.", self.update("auto"))
        self.assertEqual(self.in_use(), ("one", self.first))
        self.assertEqual(self.calls("cargo.log"), [])

    def test_check_only_announces(self):
        second = self.release("two")
        self.assertIn(f"Available: PengVIn {second[:8]}", self.update("check"))
        self.assertIn("Better two.", self.versions.available()["changes"])
        self.assertEqual(self.in_use(), ("one", self.first))

    def test_update_and_back_and_forward(self):
        second = self.release("two")
        out = self.update("auto")
        self.assertIn('"stage": "Building PengVIn', out)
        self.assertEqual(self.in_use(), ("two", second))
        self.assertEqual((self.root / "bin/vi-rtx8").read_text(), "two\nour change\n")
        self.assertEqual(self.calls("vi.log"), ["check new", "setup ", "check new"])
        self.assertEqual(self.versions.state["event"]["kind"], "updated")
        self.assertEqual(self.git("rev-parse", "HEAD"), self.first)
        self.assertEqual(len(list((self.root / ".local/backups").glob("*.zip"))), 1)

        self.update("revert")
        self.assertEqual(self.in_use(), ("one", self.first))
        self.assertEqual((self.root / ".local/config/rtx8.toml").read_text(), "settings of one\n")
        self.assertEqual((self.root / "saves/saves/SARC1").read_text(), "progress")
        self.assertEqual(self.versions.state["event"]["kind"], "reverted")
        self.assertEqual(self.versions.state["skipped"], second)
        self.update("auto")
        self.assertEqual(self.in_use(), ("one", self.first))

        self.update("revert", second)
        self.assertEqual(self.in_use(), ("two", second))
        self.assertEqual(self.versions.state["event"]["kind"], "updated")
        self.assertNotIn("skipped", self.versions.state)
        self.assertEqual(self.versions.newer(), [])

    def test_a_newer_release_ends_the_skip(self):
        second = self.release("two")
        self.update("auto")
        self.update("revert")
        third = self.release("three")
        self.update("auto")
        self.assertEqual(self.in_use(), ("three", third))
        self.assertEqual([info["commit"] for info in self.versions.earlier()], [self.first, second])

    def test_a_skipped_version_can_be_asked_for(self):
        second = self.release("two")
        self.update("auto")
        self.update("revert")
        builds = self.calls("cargo.log")
        self.update("install")
        self.assertEqual(self.in_use(), ("two", second))
        self.assertEqual(self.calls("cargo.log"), builds)

    def test_failures_before_the_swap(self):
        second = self.release("two")
        for step in ("fail-build", "fail-test", "fail-check"):
            with self.subTest(step):
                self.write(step, "")
                self.update("install", code=1)
                self.assertEqual(self.in_use(), ("one", self.first))
                self.assertEqual(self.versions.state["failed"]["commit"], second)
                builds = self.calls("cargo.log")
                self.update("auto")
                self.assertEqual(self.calls("cargo.log"), builds, "It tried a broken release again by itself")
                (self.root / step).unlink()
        self.update("install")
        self.assertEqual(self.in_use(), ("two", second))
        self.assertNotIn("failed", self.versions.state)

    def test_conflicting_changes(self):
        self.release("two", ours="their file\n")
        self.assertIn("conflicts with", self.update("auto", code=1))
        self.assertEqual(self.in_use(), ("one", self.first))

    def test_failed_setup_restores_everything(self):
        self.release("two")
        self.write("fail-setup", "")
        self.update("auto", code=1)
        self.assertEqual(self.in_use(), ("one", self.first))
        self.assertEqual((self.root / ".local/config/rtx8.toml").read_text(), "settings of one\n")

    def test_power_cut_during_the_swap(self):
        self.release("two")
        with patch.object(Versions, "recover"), patch.object(Versions, "check_game", side_effect=[None, OSError("cut")]):
            self.update("auto", code=1)
        self.assertEqual(self.versions.state["unfinished"], self.first)
        self.assertEqual((self.root / "bin/vi-rtx8").read_text().split()[0], "two")
        self.write("offline", "")
        self.update("check", code=1)
        self.assertEqual(self.in_use(), ("one", self.first))

    def test_stopping_never_cuts_a_swap(self):
        second = self.release("two")
        self.write("stop", "")
        self.update("auto")
        self.assertTrue(self.versions.stopped)
        self.assertEqual(self.in_use(), ("two", second))

    def test_stopping_a_build(self):
        self.release("two")
        self.write("slow", "")
        wait = 'for i in $(seq 100); do [ -e "$1/building" ] && break; sleep .05; done; kill -TERM $2'
        helper = subprocess.Popen(["bash", "-c", wait, "-", self.root, str(os.getpid())])
        self.addCleanup(helper.wait)
        self.assertIn("Stopped.", self.update("auto", code=130))
        self.assertEqual(self.in_use(), ("one", self.first))
        self.assertNotIn("failed", self.versions.state)

    def test_a_running_game_delays_the_update(self):
        second = self.release("two")
        with (self.root / ".local/session.lock").open("a") as game:
            fcntl.flock(game, fcntl.LOCK_EX)
            self.update("auto", code=1)
            self.assertEqual(self.in_use(), ("one", self.first))
        self.assertNotIn("failed", self.versions.state)
        self.update("auto")
        self.assertEqual(self.in_use(), ("two", second))

    def test_two_updaters(self):
        self.update("check")
        before = self.versions.state
        with (self.root / ".local/updates/lock").open("a") as other:
            fcntl.flock(other, fcntl.LOCK_EX)
            self.assertIn("Another update is running", self.update("check", code=1))
        self.assertEqual(self.versions.state, before)

    def test_old_versions_are_removed(self):
        for name in ("two", "three", "four"):
            self.release(name)
            self.update("auto")
        kept = [info["changes"][-1] for info in self.versions.earlier()]
        self.assertEqual(kept, ["Better three.", "Better two."])
        self.assertEqual(len(list((self.root / ".local/updates/versions").iterdir())), 3)

    def test_a_build_that_is_not_a_release(self):
        self.write("bin/vi-rtx8.revision", "a" * 40)
        self.assertIn("not one of PengVIn's releases", self.update("auto"))
        self.assertEqual(self.calls("cargo.log"), [])

    def test_offline(self):
        self.write("offline", "")
        self.update("auto", code=1)
        self.assertIn("connection", self.versions.state["error"]["text"])

    def test_nothing_to_go_back_to(self):
        self.assertIn("no earlier version", self.update("revert", code=1))


if __name__ == "__main__":
    unittest.main()
