from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

from test_report import PHASES, seconds, summarize


class ReportTests(unittest.TestCase):
    def test_gpu_unit_test_command_includes_the_binary_only_client(self):
        workflow = Path(__file__).resolve().parents[1] / "workflows" / "ci.yml"
        commands = [
            match.group()
            for match in re.finditer(
                r"cargo test [^\n]*-p engine-client[^\n]*\\\n[^\n]*",
                workflow.read_text(),
            )
            if "--no-run" not in match.group()
        ]
        self.assertEqual(len(commands), 1)
        self.assertIn("--bins", commands[0])
        self.assertIn("--lib", commands[0])

    def test_all_literal_workflow_phase_names_are_supported(self):
        workflows = Path(__file__).resolve().parents[1] / "workflows"
        phases = set()
        for workflow in workflows.glob("*.yml"):
            phases.update(re.findall(r"--phase ([a-z][a-z-]*)", workflow.read_text()))
        self.assertTrue({"lyon", "gpu-check", "gpu-text", "physics-diagnostics"}.issubset(phases))
        self.assertEqual(phases - PHASES.keys(), set())

    def test_focused_regression_phases_are_accepted_by_cli(self):
        with TemporaryDirectory() as directory:
            command = [sys.executable, str(Path(__file__).with_name("test_report.py")),
                       "--timings-dir", directory]
            for phase in ("lyon", "gpu-check", "gpu-text", "physics-diagnostics"):
                command.extend(["--phase", phase])
            command.append(str(Path(directory) / "missing.xml"))
            result = subprocess.run(command, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.count("Not recorded"), 4)

    def test_wall_time_is_separate_from_overlapping_test_durations(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "build.seconds").write_text("3.50\n")
            (root / "workspace.seconds").write_text("Command exited with non-zero status 100\n5.25\n")
            report = root / "junit.xml"
            report.write_text('''<testsuites time="5.0"><testsuite>
                <testcase classname="physics" name="slow" time="4.5"/>
                <testcase classname="physics" name="broken" time="4"><failure/></testcase>
                <testcase classname="ui" name="error" time="0.1"><error/></testcase>
                <testcase classname="ui" name="ignored"><skipped/></testcase>
                </testsuite></testsuites>''')
            text = summarize(root, [report], "false")
            self.assertIn("| Execute workspace tests | 5.25s |", text)
            self.assertIn("| 1 | 2 | 1 | 5.00s |", text)
            self.assertIn("| physics | slow | PASS | 4.500s |", text)
            self.assertLess(text.index("| slow |"), text.index("| broken |"))
            self.assertNotIn("| ignored |", text)
            self.assertIn("non-exact hit can still restore", text)

    def test_missing_reports_are_explicit_not_reported_as_passing(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "workspace.seconds").write_text("")
            (root / "empty.xml").write_text("")
            text = summarize(root, [root / "absent.xml", root / "empty.xml"])
            self.assertIn("Not produced", text)
            self.assertEqual(text.count("Not produced"), 2)
            self.assertEqual(text.count("Not recorded"), len(PHASES))
            self.assertNotIn("| PASS |", text)

    def test_test_names_are_escaped_and_slowest_list_is_bounded(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            report = root / "junit.xml"
            report.write_text('''<testsuites time="3"><testsuite>
                <testcase classname="&lt;binary&gt;" name="a|b&#10;c" time="2"/>
                <testcase classname="ignored-by-limit" name="fast" time="1"/>
                </testsuite></testsuites>''')
            text = summarize(root, [report], limit=1)
            self.assertIn("&lt;binary&gt; | a&#124;b c |", text)
            self.assertNotIn("ignored-by-limit", text)

    def test_separate_workflows_report_only_their_expected_phases(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "build.seconds").write_text("3.50\n")
            (root / "ui.seconds").write_text("8.00\n")
            text = summarize(root, [], phases=("build", "workspace", "ui", "kms"))
            self.assertIn("| Compile workspace (optimized CI profile) | 3.50s |", text)
            self.assertEqual(text.count("Not recorded"), 2)
            self.assertIn("| Execute UI tests (serial, real-time application) | 8.00s |", text)
            text = summarize(root, [], phases=("build", "ui"))
            self.assertIn("| Execute UI tests (serial, real-time application) | 8.00s |", text)
            self.assertNotIn("Not recorded", text)
            self.assertNotIn("Execute workspace tests", text)
            self.assertNotIn("Build and test vendored LinuxKMS", text)

    def test_cli_accepts_repeated_phases_and_rejects_unknown_phases(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            command = [
                sys.executable, str(Path(__file__).with_name("test_report.py")),
                "--timings-dir", str(root), "--phase", "build", "--phase", "ui",
                str(root / "missing.xml"),
            ]
            result = subprocess.run(command, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.count("Not recorded"), 2)
            self.assertIn("Not produced", result.stdout)
            self.assertNotIn("Execute workspace tests", result.stdout)
            result = subprocess.run(
                command + ["--phase", "unknown"], capture_output=True, text=True, timeout=10,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("invalid choice", result.stderr)

    def test_invalid_durations_are_rejected(self):
        for value in ["nan", "inf", "-1", "not a duration"]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                seconds(value)

    def test_ui_budget_is_separate_from_test_success_and_handles_missing_timings(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            for recorded, outcome in [(None, "Not recorded"), ("", "Not recorded"),
                                      ("300\n", "within budget"),
                                      ("Command exited with non-zero status 100\n301\n", "OVER BUDGET")]:
                with self.subTest(recorded=recorded):
                    if recorded is not None:
                        (root / "ui.seconds").write_text(recorded)
                    text = summarize(root, [], phases=("ui",), ui_budget_seconds=300)
                    self.assertIn(f"PR UI smoke budget: **300s** — **{outcome}**", text)
            self.assertNotIn("smoke budget", summarize(root, [], phases=("ui",)))

    def test_ui_budget_warning_reaches_stderr_when_summary_is_redirected(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            command = [sys.executable, str(Path(__file__).with_name("test_report.py")),
                       "--timings-dir", directory, "--phase", "ui", "--ui-budget-seconds", "300",
                       str(root / "missing.xml")]
            for duration, warning in [(299.9, False), (300, False), (300.1, True)]:
                with self.subTest(duration=duration):
                    (root / "ui.seconds").write_text(str(duration))
                    result = subprocess.run(command, capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual("::warning" in result.stderr, warning)
                    self.assertNotIn("::warning", result.stdout)
                    self.assertIn("Not produced", result.stdout)
            for invalid in ["0", "-1", "nan", "inf"]:
                with self.subTest(invalid=invalid):
                    result = subprocess.run(command + ["--ui-budget-seconds", invalid],
                                            capture_output=True, text=True, timeout=10)
                    self.assertNotEqual(result.returncode, 0)


if __name__ == "__main__":
    unittest.main()
