import os
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

import telemetry


class Telemetry(unittest.TestCase):
    def test_gpu_row(self):
        line = ", ".join(["80", "[N/A]"] + ["1"] * (len(telemetry.GPU_FIELDS) - 2))
        row = telemetry.gpu_row(line)
        self.assertEqual((row["gpu_c"], row["gpu_mhz"]), ("80", ""))
        self.assertEqual(telemetry.gpu_row("driver error"), {})

    def test_records_without_nvidia_smi(self):
        with (
            tempfile.TemporaryDirectory() as folder,
            patch.object(telemetry, "FOLDER", Path(folder)),
            patch.object(telemetry, "PERIOD", 0.05),
            patch.object(telemetry.subprocess, "Popen", side_effect=FileNotFoundError),
        ):
            with telemetry.recording() as path:
                time.sleep(0.4)
            self.assertGreater(len(path.read_text().splitlines()), 2)
            self.assertIn("CPU throttle", telemetry.summary(path))

    def test_off(self):
        with patch.dict(os.environ, VI_TELEMETRY="off"), telemetry.recording() as path:
            self.assertIsNone(path)

    def test_summary_counts_growth_across_minutes(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "log.csv"
            rows = [("2026-01-01T00:00:58Z", 100), ("2026-01-01T00:01:00Z", 700)]
            blank = "," * (len(telemetry.FIELDS) - 6)
            path.write_text(
                ",".join(telemetry.FIELDS) + "\n" + "".join(f"{t},90,1000,2000,50,{v}{blank}\n" for t, v in rows)
            )
            self.assertEqual(telemetry.summary(path).splitlines()[-1].split()[4], "600")

    def test_summary_reads_gpu_reasons(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "log.csv"
            with path.open("w", newline="") as file:
                out = telemetry.csv.DictWriter(file, telemetry.FIELDS)
                out.writeheader()
                for reason in ("0x0000000000000001", "0x0000000000000024"):
                    out.writerow({"time": "2026-01-01T00:00:00Z", "gpu_reasons": reason})
            self.assertEqual(telemetry.summary(path).splitlines()[-1].split()[-2:], ["50", "50"])


if __name__ == "__main__":
    unittest.main()
