"""The app with its own settings folder, made-up sessions and a stand-in for ./vi."""

import json
import os
import tempfile
import time
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtCore import Qt, QThreadPool
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication, QMessageBox

from ui import archive, model, runner, sessions, state, system, updates
from ui.dialogs import ControlsDialog, ProfilesDialog, TextDialog
from ui.original import Original
from ui.pages.sessions import compared
from ui.window import PAGES, Window

LITE = {"display.frame_generation": "lite", "display.frame_generation_frames": "2"}


class ModelTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)

    def write(self, name, text):
        path = self.folder / name
        path.write_text(text if isinstance(text, str) else json.dumps(text))
        return path

    def test_failure_reasons(self):
        log = "device fault: the card was in frame generation list 42\nVK_ERROR_DEVICE_LOST\nexit 1"
        self.assertIn("frame generation", model.failure_reason(log, 1))
        kernel = "device fault: card in frame generation list 42 past start DLSS kernel Kernel_DL1Net_Output"
        self.assertIn("DLSS frame generation kernel", model.failure_reason(kernel + "\n" + log, 1))
        restart = log + "\nThe graphics card did not recover. Restart the computer."
        self.assertIn("restart the computer", model.failure_reason(restart, 1))
        self.assertIn("Xid 109", model.failure_reason("VK_ERROR_DEVICE_LOST\nXid 109", 1))
        self.assertEqual(model.failure_reason("Missing game files", 1), "Missing game files")

    def test_only_known_options(self):
        for pair in ("paths.game=/tmp", "display.output=1x1", "adaptive=10", "adaptive"):
            with self.assertRaises(ValueError):
                model.checked_options([pair])
        self.assertEqual(model.checked_options(["adaptive=true"]), {"adaptive": "true"})

    def test_unusable_settings_are_ignored(self):
        self.assertEqual(model.settings(self.write("prefs", "{bad")), {})
        data = {
            "preset": 30,
            "overrides": {"rtx8": {"display.output": "bad", "adaptive": "true", "driver.gpu": "x"}},
            "profiles": {"bad": {"display.output": "invalid"}, "other": {"x": 4}},
        }
        self.assertEqual(model.settings(self.write("prefs", data)), {"overrides": {"rtx8": {"adaptive": "true"}}})

    def test_settings_of_the_old_launcher(self):
        old = {"runtime": 0, "mode0": 1, "shared_saves": True, "library0": {"Mine": LITE}, "profile00": LITE}
        expected = {"preset": 1, "shared_saves": True, "profiles": {"Mine": LITE}, "overrides": {"rtx8": LITE}}
        self.assertEqual(model.settings(self.write("prefs", old)), expected)
        self.assertEqual(model.settings(self.write("prefs", expected)), expected)

    def test_shader_progress(self):
        value, text = model.shader_stats("shaders: 10/120 (8%), 3 compiled, 7 cached, 0 failed, 5s")
        self.assertEqual(value, 8)
        self.assertIn("120 jobs", text)
        value, text = model.shader_stats(
            "shaders: first uses known 8711, precompiled 8711\nshaders: failed 148: translation 148"
        )
        self.assertEqual(value, 100)
        self.assertIn("148 failed", text)

    def test_key_bindings(self):
        self.assertEqual(
            model.bindings("KEYS\n  Left click        Attack\n  Right click       Aim"),
            [("Keys", "Left click", "Attack"), ("Keys", "Right click", "Aim")],
        )

    def test_graphics_card_reading(self):
        line = "0x28E010DE, NVIDIA GeForce RTX 4060 Laptop GPU, 41, 5, [N/A], 1024, 8188, 620.85.02"
        reading = system.smi_reading(line, "0x28e0")
        self.assertEqual((reading.name, reading.temperature, reading.power), ("RTX 4060", 41, None))
        self.assertEqual(reading.vram, (1024, 8188))
        self.assertIsNone(system.smi_reading("NVIDIA-SMI has failed", "0x28e0"))

    def test_archives(self):
        slot = self.folder / "saves/SARC0015~example/slot"
        slot.parent.mkdir(parents=True)
        slot.write_bytes(b"data")
        slot.with_name("link").symlink_to(slot)
        (self.folder / "other").write_text("ignored")
        files, slots = archive.inventory(self.folder)
        self.assertEqual((len(files), slots), (1, ["SARC0015"]))
        target = archive.back_up(self.folder, "test", self.folder / "backups")
        with zipfile.ZipFile(target) as made:
            self.assertEqual(made.namelist(), ["saves/SARC0015~example/slot"])
        self.assertTrue(archive.verify(target)[0])
        self.assertEqual([path for _, path, _ in archive.backups(target.parent)], [target])
        target.write_bytes(b"invalid")
        self.assertFalse(archive.verify(target)[0])
        self.assertIsNone(archive.back_up(self.folder / "missing", "test", self.folder / "backups"))

    def test_session_report(self):
        log = self.write("20261228-200840-77124.log", "")
        self.assertEqual(sessions.read_session(log).outcome, "No report")
        self.assertIsNotNone(sessions.read_session(log).start)
        report = {
            "started": "2026-12-28T20:08:40+0000",
            "ended": "2026-12-28T21:01:04+0000",
            "outcome": "device_lost",
            "xids": [{"number": 109}],
            "settings": {"display": {"output": "1920x1080", "frame_generation": "fsr", "frame_generation_frames": 2}},
        }
        self.write("20261228-200840-77124.json", report)
        self.write("20261228-200840-77124.kernel.log", "")
        (found,) = sessions.sessions(self.folder)
        self.assertEqual((found.codes, found.failed, found.seconds), ((109,), True, 3144))
        self.assertIn("Xid 109", found.outcome)
        self.assertEqual(found.config, "1920 × 1080, frame generation FSR 2×")

    def test_sensor_log_of_a_session(self):
        header = "time,cpu_c,gpu_c,cpu_mhz_mean,gpu_mhz\n"
        early = self.write("20261229-000000.csv", header + "2026-12-29T00:10:00Z,70,60,3000,2000\n")
        late = self.write("20261229-020000.csv", header + "2026-12-29T02:30:00Z,90,,1800,2535\n")

        def at(text):
            return sessions.moment(f"2026-12-29T{text}+0000").timestamp()

        self.assertEqual(sessions.sensor_log(at("00:00:01"), self.folder), early)
        self.assertEqual(sessions.sensor_log(at("02:00:03"), self.folder), late)
        self.assertIsNone(sessions.sensor_log(at("01:00:00"), self.folder))
        self.assertIsNone(sessions.sensor_log(None, self.folder))
        sensors = sessions.read_sensors(late)
        self.assertEqual(sensors["cpu_c"], [(at("02:30:00"), 90.0)])
        self.assertNotIn("gpu_c", sensors)


class WindowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.path = self.folder / "preferences.json"
        self.runs = self.folder / "runs"
        self.runs.mkdir()
        for name, rates in (("20261228-100000-1", (20, 40)), ("20261228-110000-2", (30, 60))):
            self.record(name, rates)
        real = sessions.sessions
        for target in (
            patch.object(sessions, "sessions", lambda: real(self.runs)),
            patch.multiple(runner, LOGS=self.folder / "logs", ROOT=self.folder),
            patch.multiple(updates, LOGS=self.folder / "logs", ROOT=self.folder),
            patch.object(state, "ROOT", self.folder),
            patch.dict(os.environ, HOME=str(self.folder / "home")),
            patch.object(state, "card", lambda: Path("/example")),
        ):
            target.start()
            self.addCleanup(target.stop)
        self.window = self.open()

    def open(self):
        window = Window(self.path)
        self.addCleanup(self.close, window)
        window.show()
        self.settle()
        return window

    def close(self, window):
        QThreadPool.globalInstance().waitForDone(4000)
        window.runner.command = ""
        window.close()
        window.deleteLater()
        self.app.processEvents()

    def record(self, name, rates):
        """Ten seconds at each rate, in the format of the game's log."""
        lines, frame, draws = [], 1, 5000
        for index, rate in enumerate((0, *rates)):
            frame, draws = frame + 10 * rate, draws + 50000 * rate
            lines.append(
                f"2026-12-28T10:00:{index * 10:02d}Z d3d12x PresentX frame={frame} x presented=true draws={draws}"
            )
        (self.runs / f"{name}.log").write_text("\n".join(lines))

    def settle(self):
        QThreadPool.globalInstance().waitForDone(4000)
        self.app.processEvents()

    def facts(self, window=None):
        return [select.currentText() for select in (window or self.window).pages["Play"].choices.values()]

    def saved(self):
        return model.settings(self.path)

    def ready_to_play(self):
        """A stand-in game and ./vi that print how they were called."""
        script = '#!/bin/sh\necho "$@"\necho "power=$VI_POWER game=$VI_GAME"\n'
        script += '[ "$1" = shaders ] && echo "shaders: 30/30 (100%), 30 compiled, 0 cached, 0 failed, 2s"\n'
        script += '[ -e fail ] && echo "VK_ERROR_DEVICE_LOST Xid 109" && exit 1\nexit 0\n'
        (self.folder / "vi").write_text(script)
        (self.folder / "vi").chmod(0o755)
        (self.folder / "game_scarlett_master.exe").touch()
        (self.folder / "bin").mkdir()
        (self.folder / "bin/vi-rtx8").touch()
        self.window.state.set_game(self.folder)
        self.window.state.set("shared_saves", False)

    def wait_for_end(self):
        self.assertTrue(self.window.runner.process.waitForFinished(5000))
        self.settle()
        self.assertFalse(self.window.runner.active)

    def test_pages_fit_without_sideways_scrolling(self):
        w = self.window
        w.resize(w.minimumSize())
        for index, name in enumerate(PAGES):
            w.tabs.button(index).click()
            self.app.processEvents()
            self.assertIs(w.stack.currentWidget(), w.pages[name])
            self.assertLessEqual(w.pages[name].minimumSizeHint().width(), w.width(), name)
        self.assertEqual(w.size(), w.minimumSize())

    def test_play_shows_the_last_session(self):
        w, page = self.window, self.window.pages["Play"]
        self.assertEqual(page.score.text(), "45")
        self.assertEqual([name for name, _, _ in page.chart.series], ["Base"])
        for link, name in ((page.more, "Sessions"), (page.saved, "Saves")):
            w.goto("Play")
            link.click()
            self.assertIs(w.stack.currentWidget(), w.pages[name])
        for path in self.runs.iterdir():
            path.unlink()
        w.reload()
        self.settle()
        self.assertEqual((page.score.text(), page.chart.series), ("", []))
        self.assertTrue(page.more.isHidden())

    def test_banner_shows_only_on_play(self):
        w = self.window
        self.assertTrue(w.pages["Play"].banner.isVisible())
        w.goto("Graphics")
        self.assertFalse(w.pages["Play"].banner.isVisible())

    def test_presets_keep_their_own_overrides(self):
        w = self.window
        play = w.pages["Play"].preset
        w.state.choose("display.output", "1280x720")
        self.assertEqual(self.facts()[0], "1280 × 720")
        play.button(1).click()
        self.assertEqual(self.facts()[0], "1600 × 900")
        self.assertTrue(w.pages["Graphics"].preset.button(1).isChecked())
        again = self.open()
        self.assertEqual(again.state.preset, 1)
        again.pages["Play"].preset.button(0).click()
        self.assertEqual(self.facts(again)[0], "1280 × 720")
        again.pages["Graphics"].reset.click()
        self.assertNotIn("overrides", self.saved())
        again.state.set("remember", False)
        again.state.select_preset(1)
        self.assertEqual(self.open().state.preset, 0)

    def test_play_changes_the_next_launch(self):
        w, page = self.window, self.window.pages["Play"]
        select = page.choices["display.output"]
        select.setCurrentIndex(select.findData("1280x720"))
        select.activated.emit(select.currentIndex())
        self.assertEqual(self.saved()["overrides"]["rtx8"], {"display.output": "1280x720"})
        self.assertTrue(select.property("changed"))
        self.assertEqual(w.pages["Graphics"].options["display.output"].control.currentData(), "1280x720")
        w.state.choose("display.upscaler", "off")
        self.assertFalse(page.choices["display.upscaler_quality"].isEnabled())

    def test_graphics_controls(self):
        page = self.window.pages["Graphics"]
        self.window.goto("Graphics")
        output = page.options["display.output"]
        output.control.setCurrentIndex(output.control.findData("1280x720"))
        output.control.activated.emit(0)
        sync = page.options["display.vsync"]
        sync.control.click()
        self.assertEqual(self.saved()["overrides"]["rtx8"], {"display.output": "1280x720", "display.vsync": "true"})
        self.assertTrue(sync.control.changed)
        output.restore.click()
        self.assertEqual(self.window.state.overrides, {"display.vsync": "true"})
        self.assertTrue(output.restore.isHidden())
        sync.control.click()
        self.assertEqual(self.window.state.overrides, {})

    def test_graphics_search_and_dependencies(self):
        w, page = self.window, self.window.pages["Graphics"]
        w.goto("Graphics")
        motion = page.options["display.fsr_motion"]

        def visible():
            return [key for key, option in page.options.items() if option.isVisible()]

        page.search.setText("fsr motion")
        self.assertEqual(visible(), ["display.fsr_motion"])
        w.state.choose("display.frame_generation", "lite")
        self.assertFalse(motion.control.isEnabled())
        self.assertIn("Requires FSR 2×", motion.note.text())
        w.state.choose("display.frame_generation", "fsr")
        w.state.choose("display.frame_generation_frames", "2")
        self.assertTrue(motion.control.isEnabled())
        page.search.setText("nothing like this")
        self.assertTrue(page.empty.isVisible())
        page.search.clear()
        page.only_changed.setChecked(True)
        self.assertEqual(set(visible()), set(w.state.overrides))
        page.tabs.button(1).click()
        self.assertFalse(page.only_changed.isChecked())
        self.assertIn("display.upscaler", visible())

    def test_profiles(self):
        w = self.window
        w.state.choose("display.output", "1280x720")
        dialog = ProfilesDialog(w)
        dialog.create("Small")
        self.assertEqual(self.saved()["profiles"]["Small"]["display.output"], "1280x720")
        with patch.object(QMessageBox, "information") as told:
            dialog.create("small")
        told.assert_called_once()
        self.assertEqual(list(dialog.profiles), ["Small"])
        w.state.choose("display.output", "1600x900")
        dialog.preview()
        self.assertIn("1600 × 900 → 1280 × 720", dialog.details.toPlainText())
        dialog.use.click()
        self.assertEqual(self.facts()[0], "1280 × 720")
        dialog = ProfilesDialog(w)
        dialog.remove()
        self.assertFalse(dialog.use.isEnabled())
        self.assertNotIn("profiles", self.saved())

    def test_blocked_launches(self):
        w, page = self.window, self.window.pages["Play"]
        self.ready_to_play()
        self.assertIsNone(w.state.blocked)
        (self.folder / "bin/vi-rtx8").unlink()
        self.assertIn("runtime is missing", w.state.blocked[0])
        w.state.choose("display.frame_generation", "lite")
        w.state.choose("display.upscaler", "off")
        self.assertFalse(page.start.isEnabled())
        page.fix.click()
        self.assertIs(w.stack.currentWidget(), w.pages["Graphics"])
        w.state.replace_overrides({})
        w.state.game = self.folder / "elsewhere"
        w.state.changed.emit()
        self.assertIn("Game files are missing", page.reason.text())
        self.assertEqual(page.headline.state, "Can’t start yet.")
        page.fix.click()
        self.assertIs(w.stack.currentWidget(), w.pages["Setup"])
        with patch.object(state, "PENGVIN_SAVES", self.folder / "none"):
            w.state.set_game(self.folder)
            w.state.set("shared_saves", True)
            self.assertEqual(w.state.blocked[1], "Saves")

    def test_running_each_command(self):
        w = self.window
        self.ready_to_play()
        w.state.set("boost", False)
        w.state.choose("display.output", "1280x720")
        setup = w.pages["Setup"]
        prepare = next(b for b in setup.locked if getattr(b, "text", str)() == "Prepare")
        check = next(b for b in setup.locked if getattr(b, "text", str)() == "Check")
        for command, control in (
            ("play", w.pages["Play"].start),
            ("check", check),
            ("shaders", prepare),
        ):
            control.click()
            self.assertEqual(w.runner.command, command)
            self.assertFalse(w.pages["Play"].start.isEnabled())
            self.assertFalse(w.pages["Graphics"].form.isEnabled())
            self.assertFalse(w.pages["Saves"].backup.isEnabled())
            self.wait_for_end()
            self.assertTrue(w.pages["Play"].start.isEnabled())
            out = w.runner.log.read_text()
            self.assertTrue(out.startswith(f"{command} --preset rtx8"), out)
            self.assertEqual("--first-uses" in out, command == "shaders")
            self.assertIn("--saves private --option display.output=1280x720", out)
            self.assertIn(f"power=off game={self.folder}", out)
        self.assertEqual(w.runner.log.name, "prepare.log")

    def updater(self, script="exit 0", **state):
        """A stand-in for ./update, and what it left behind."""
        new, old = {"commit": "b" * 40, "changes": ["Better."]}, {"commit": "a" * 40, "changes": ["Good."]}
        home = self.folder / ".local/updates"
        home.mkdir(parents=True, exist_ok=True)
        (self.folder / "bin/vi-rtx8.revision").write_text("a" * 40)
        state = {"releases": [new, old], "checked": "2026-12-29T03:00:00+00:00"} | state
        (home / "state.json").write_text(json.dumps(state))
        (self.folder / "update").write_text(f'#!/bin/bash\necho "$@" >> calls\n{script}\n')
        (self.folder / "update").chmod(0o755)
        self.window.updates.changed.emit()

    def wait_until(self, done):
        limit = time.monotonic() + 8
        while not done() and time.monotonic() < limit:
            QTest.qWait(20)
        self.assertTrue(done())

    def calls(self):
        path = self.folder / "calls"
        return path.read_text().splitlines() if path.exists() else []

    def test_version_line(self):
        w, page = self.window, self.window.pages["Play"]
        self.ready_to_play()
        self.updater()
        self.assertEqual(page.version.text(), "PengVIn aaaaaaaa")
        self.assertIn("bbbbbbbb is available", page.news.full)
        self.assertFalse(page.update_now.isHidden())
        self.assertTrue(page.back.isHidden())
        self.updater(failed={"commit": "b" * 40, "text": "It did not build."})
        self.assertIn("failed", page.news.full)
        self.updater(skipped="b" * 40)
        self.assertIn("will not install by itself", page.news.full)
        kept = self.folder / ".local/updates/versions/bbbbbbbbbbbb"
        (kept / "deps").mkdir(parents=True)
        (kept / "vi-rtx8").touch()
        (kept / "version.json").write_text(json.dumps({"commit": "b" * 40, "used": "2026"}))
        w.updates.changed.emit()
        self.assertTrue(page.back.isHidden(), "A newer version is not one to go back to")
        (kept / "version.json").write_text(json.dumps({"commit": "c" * 40, "used": "2026"}))
        w.updates.changed.emit()
        self.assertFalse(page.back.isHidden())
        self.assertTrue(w.pages["Setup"].back.isEnabled())
        self.assertEqual([place for place, _ in w.updates.news()], ["Not installed", "In use"])

    def test_a_game_in_the_separate_pengvin_goes_first(self):
        w = self.window
        self.ready_to_play()
        self.updater("trap 'exit 130' TERM\n[ -e built ] && exit 0\ntouch built\nsleep 9 & wait")
        w.updates.routine()
        self.wait_until(lambda: (self.folder / "built").exists())
        with patch.object(Original, "processes", lambda _: ["gui", "run"]):
            w.updates.watch()
            self.wait_until(lambda: not w.updates.active)
            w.updates.watch()
            self.assertFalse(w.updates.active)
            self.assertIn("continues after the game", w.pages["Play"].news.full)
        w.updates.watch()
        self.wait_until(lambda: not w.updates.active)
        self.assertEqual(self.calls(), ["auto", "auto"])

    def test_automatic_updates(self):
        w, setup = self.window, self.window.pages["Setup"]
        self.ready_to_play()
        self.updater()
        w.updates.routine()
        self.wait_until(lambda: not w.updates.active)
        setup.automatic.click()
        self.assertIs(self.saved()["updates"], False)
        w.updates.routine()
        self.wait_until(lambda: not w.updates.active)
        setup.automatic.click()
        self.wait_until(lambda: not w.updates.active)
        self.assertEqual(self.calls(), ["auto", "check", "auto"])
        self.updater("echo It did not build. >&2; exit 1")
        setup.update_now.click()
        self.wait_until(lambda: not w.updates.active)
        self.assertEqual(w.status.full, "It did not build.")

    def test_the_game_goes_before_a_build(self):
        w, page = self.window, self.window.pages["Play"]
        self.ready_to_play()
        mark = 'echo \'::overpass {"stage": "Building", "percent": 40}\''
        self.updater(f"trap 'exit 130' TERM\n[ -e built ] && exit 0\ntouch built\n{mark}\nsleep 9 & wait")
        w.updates.routine()
        self.wait_until(lambda: "Building 40%" in page.news.full)
        page.start.click()
        self.assertTrue(w.updates.stopping)
        self.wait_until(lambda: self.calls() == ["auto", "auto"] and not w.updates.active)
        self.assertTrue(w.runner.log.read_text().startswith("play "))
        self.assertTrue(page.start.isEnabled())

    def test_closing_waits_for_the_update(self):
        w = self.window
        self.ready_to_play()
        self.updater("trap 'sleep .3; touch finished; exit 0' TERM\necho ready\nsleep 9 & wait")
        w.updates.routine()
        self.wait_until(lambda: "ready" in w.updates.log.read_text())
        w.close()
        self.assertTrue(w.isVisible())
        self.wait_until(lambda: not w.isVisible())
        self.assertTrue((self.folder / "finished").exists())

    def test_failed_game_opens_its_session(self):
        w = self.window
        self.ready_to_play()
        (self.folder / "fail").touch()
        w.pages["Sessions"].list.setCurrentRow(1)
        w.pages["Play"].start.click()
        self.record("20261228-120000-3", (25,))
        self.wait_for_end()
        self.assertIs(w.stack.currentWidget(), w.pages["Sessions"])
        self.assertEqual(w.pages["Sessions"].session.path.stem, "20261228-120000-3")
        self.assertIn("Xid 109", w.status.full)

    def test_launch_progress(self):
        w = self.window
        w.state.prefs["minimize"] = False
        w.runner.command, w.runner.log, w.runner.began = "play", self.folder / "launch.log", time.monotonic()
        w.runner.phase = "Starting game"
        w.runner.started.emit("play")
        start = w.pages["Play"].start
        for text, shown in (
            ("shaders: 10/20 (50%), 0 failed\n", "Preparing shaders 50%"),
            ("shaders: failed 0: translation 0\n", "Loading game"),
            ("INFO pengvin_gpu::d3d12x::backend: first frame presented\n", "Playing"),
        ):
            w.runner.log.write_text(text)
            w.runner.poll()
            self.assertEqual(start.text().strip(), shown)
        self.assertEqual(w.pages["Play"].headline.state, "Playing now.")
        self.assertTrue(w.meter.isHidden())
        w.close()
        self.assertTrue(w.isMinimized())

    def test_sessions(self):
        w, page = self.window, self.window.pages["Sessions"]
        w.goto("Sessions")
        self.assertEqual(page.list.count(), 2)
        self.assertEqual(page.figures[0].text(), "45.0")
        self.assertEqual(page.figures[1].text(), "30.0")
        page.other.setCurrentIndex(2)
        self.settle()
        self.assertEqual(page.delta.text(), "Median +15.0 FPS, lowest +10.0 FPS")
        page.other.setCurrentIndex(1)
        self.assertIn("same session", page.delta.text())
        page.list.setCurrentRow(1)
        self.settle()
        self.assertEqual(page.figures[0].text(), "30.0")
        w.reload()
        self.settle()
        self.assertEqual(page.list.currentRow(), 1)
        page.view.button(1).click()
        self.assertEqual(page.chart.series, [])
        page.copy.click()
        self.assertIn("Median base FPS: 30.0", QApplication.clipboard().text())
        self.assertIn("no frame samples", compared(page.samples, sessions.Samples(None)))
        for path in self.runs.iterdir():
            path.unlink()
        w.reload()
        self.assertEqual(page.title.text(), "No sessions yet")
        self.assertFalse(page.log.isEnabled())

    def test_saves(self):
        w, page = self.window, self.window.pages["Saves"]
        shared = self.folder / "shared"
        (shared / "saves").mkdir(parents=True)
        (shared / "saves/slot").write_text("progress")
        with patch.object(state, "PENGVIN_SAVES", shared), patch.object(archive, "BACKUPS", self.folder / "backups"):
            w.goto("Saves")
            page.place.button(1).click()
            self.assertTrue(self.saved()["shared_saves"])
            self.assertEqual(w.state.save_dir, shared)
            page.backup.click()
        (made,) = (self.folder / "backups").glob("pengvin-*.zip")
        with zipfile.ZipFile(made) as content:
            self.assertEqual(content.read("saves/slot"), b"progress")
        self.assertIn(made.name, w.status.full)
        page.place.button(0).click()
        self.assertFalse(self.saved()["shared_saves"])

    def test_readings(self):
        w = self.window
        w.monitor.show(system.Reading("RTX 4060", "NVIDIA 620.85.02", 41, 5, 10, (1024, 8192)))
        self.assertEqual(w.reading.text(), "VRAM 1.0 of 8 GB   GPU 41 °C")
        w.monitor.show(system.Reading("RTX 4060", "NVIDIA"))
        self.assertEqual(w.reading.text(), "")
        self.assertEqual(w.pages["Setup"].readings[0].text(), "—")

    def test_text_and_controls_dialogs(self):
        w = self.window
        log = self.folder / "a.log"
        log.write_text("first\nneedle\nlast")
        dialog = TextDialog(w, "Logs", [log, self.folder / "missing.log"])
        self.assertEqual(dialog.files.count(), 1)
        dialog.search.setText("needle")
        dialog.find()
        self.assertEqual(dialog.view.textCursor().selectedText(), "needle")
        controls = ControlsDialog(w)
        controls.show()
        controls.search.setText("no such key")
        self.assertIn("Nothing matches", controls.count.text())
        controls.close()

    def test_switches_work_from_the_keyboard(self):
        control = self.window.pages["Setup"].switches["minimize"]
        self.assertEqual(control.focusPolicy(), Qt.StrongFocus)
        self.assertTrue(control.accessibleName())
        control.click()
        self.assertFalse(self.saved()["minimize"])
