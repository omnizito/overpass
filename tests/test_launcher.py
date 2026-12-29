import os
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
vi = runpy.run_path(str(ROOT / "vi"))


class LauncherTest(unittest.TestCase):
    def test_driver_branches(self):
        for branch in [620, 621]:
            self.assertTrue(vi["supported_module"](f"NVRM version: NVIDIA Open Kernel Module {branch}.10"))
        for version in [
            "Open Kernel Module 622.1",
            "NVIDIA Kernel Module 621.2",
            "Open Kernel Module 1620.1",
        ]:
            self.assertFalse(vi["supported_module"](version))

    def test_requires_full_binding(self):
        names = [vi["EXE"]] + [f"lib{i}.dll" for i in range(7)]
        lines = [f"bound  {name}: 1 hle/title, 4 win32, 0 missing" for name in names]
        complete = "\n".join(lines)
        self.assertEqual(vi["check_binding"](complete), 8)
        for bad in (
            complete.replace(vi["EXE"], "other.exe"),
            "\n".join(lines[:-1]),
            complete.replace("0 missing", "2 missing", 1),
            "",
        ):
            with self.assertRaisesRegex(SystemExit, "Binding incomplete"):
                vi["check_binding"](bad)

    def test_offline_shader_cores(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for i in range(12):
                folder = root / f"cpu{i}/topology"
                folder.mkdir(parents=True)
                (folder / "thread_siblings_list").write_text(f"{i // 2 * 2}-{i // 2 * 2 + 1}")
            allowed = set(range(12))
            self.assertEqual(vi["shader_cpus"](allowed, 16 << 30, root), set(range(0, 12, 2)))
            self.assertEqual(vi["shader_cpus"](allowed, 32 << 30, root), allowed)
            self.assertEqual(vi["shader_cpus"]({2, 4}, 16 << 30, root), {2, 4})

    def test_affinity_restored_after_shader_error(self):
        before = os.sched_getaffinity(0)
        with (
            patch.dict(
                vi["compile_shaders"].__globals__,
                {
                    "shader_cpus": lambda *_: {min(before)},
                    "run": unittest.mock.Mock(side_effect=RuntimeError("compile")),
                },
            ),
            self.assertRaisesRegex(RuntimeError, "compile"),
        ):
            vi["compile_shaders"]([], {})
        self.assertEqual(os.sched_getaffinity(0), before)

    def test_missing_game_rejected(self):
        with tempfile.TemporaryDirectory() as temp, self.assertRaisesRegex(SystemExit, "Missing or empty"):
            vi["check_files"](Path(temp), ["game_scarlett_master.exe"])

    def test_gpu_filter(self):
        with (
            patch.dict(os.environ, VI_GPU="1002:FFFF"),
            self.assertRaisesRegex(SystemExit, "No active NVIDIA"),
        ):
            vi["gpu"]()
