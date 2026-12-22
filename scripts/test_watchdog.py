import json
import subprocess
import unittest
from unittest.mock import patch

import watchdog


REPO = "test/paper-trader"
FRIDAY = {"decided_session": "2026-12-18", "next_settlement": "2026-12-21T21:30:00Z"}
MONDAY_NIGHT = watchdog.timestamp("2026-12-22T02:37:00Z")


def run_at(hour, status="completed"):
    return {"createdAt": f"2026-12-21T{hour}:00Z", "status": status}


class WatchdogTest(unittest.TestCase):
    def setUp(self):
        self.dispatch = self.patch("watchdog.subprocess.run")
        self.read = self.patch("watchdog.subprocess.check_output")
        self.sleep = self.patch("watchdog.time.sleep")

    def patch(self, name):
        mock = patch(name)
        self.addCleanup(mock.stop)
        return mock.start()

    def check(self, runs, now=MONDAY_NIGHT, schedule=FRIDAY, workflows=()):
        self.read.side_effect = [json.dumps(schedule), json.dumps(workflows), json.dumps(runs)]
        return watchdog.check(REPO, now)

    def test_monday_recovery_ignores_recent_pre_close_success(self):
        self.check([run_at("20:30")])
        self.dispatch.assert_called_once_with(
            ["gh", "workflow", "run", "account.yml", "--repo", REPO, "--ref", "main"],
            check=True, timeout=30,
        )

    def test_stale_decision_after_no_op_is_retried(self):
        self.check([run_at("22:30")])
        self.dispatch.assert_called_once()

    def test_fresh_ledger_skips_even_with_no_runs(self):
        self.check([], now=watchdog.timestamp("2026-12-21T21:29:59Z"))
        self.read.assert_called_once()
        self.dispatch.assert_not_called()

    def test_active_work_cooldown_and_attempt_limit(self):
        for status in ("queued", "pending", "in_progress", "waiting"):
            self.check([run_at("20:30", status)])
        self.check([run_at("22:00")], now=watchdog.timestamp("2026-12-21T22:05:00Z"))
        with self.assertRaisesRegex(SystemExit, "overdue"):
            self.check([run_at("21:30"), run_at("22:00"), run_at("23:00")])
        self.dispatch.assert_not_called()

    def test_inactivity_is_recoverable_but_manual_pause_is_respected(self):
        account = {"path": ".github/workflows/account.yml", "state": "disabled_manually"}
        with self.assertRaisesRegex(SystemExit, "disabled_manually"):
            self.check([], workflows=[account])
        self.dispatch.assert_not_called()
        account["state"] = "disabled_inactivity"
        self.check([], workflows=[account])
        self.assertEqual(self.dispatch.call_count, 2)
        self.assertEqual(self.dispatch.call_args_list[0].args[0][2:4], ["enable", "account.yml"])

    def test_missing_ledger_marker_never_starts_a_run(self):
        with self.assertRaisesRegex(SystemExit, "No completed decision"):
            self.check([], schedule={"decided_session": "", "next_settlement": None})
        self.dispatch.assert_not_called()

    def test_waking_with_network_down_retries_reads(self):
        self.read.side_effect = [
            subprocess.TimeoutExpired("gh", 30), json.dumps(FRIDAY),
            subprocess.CalledProcessError(1, "gh"), "[]", "[]",
        ]
        watchdog.check(REPO, MONDAY_NIGHT)
        self.assertEqual(self.sleep.call_count, 2)
        self.dispatch.assert_called_once()

    def test_read_outage_fails_without_dispatch(self):
        self.read.side_effect = subprocess.CalledProcessError(1, "gh")
        with self.assertRaises(subprocess.CalledProcessError):
            watchdog.check(REPO, MONDAY_NIGHT)
        self.assertEqual(self.read.call_count, 4)
        self.dispatch.assert_not_called()

    def test_unknown_dispatch_result_is_not_blindly_retried(self):
        self.dispatch.side_effect = subprocess.TimeoutExpired("gh", 30)
        with self.assertRaises(subprocess.TimeoutExpired):
            self.check([])
        self.dispatch.assert_called_once()
