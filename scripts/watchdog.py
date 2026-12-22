"""Start an ordinary account run if the durable ledger is overdue."""

import json
import os
import subprocess
import time
from datetime import datetime, timedelta, timezone


def timestamp(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def read_github(*args):
    # On wake the network can take a while to become usable. Only retry reads.
    for delay in (5, 15, 40, None):
        try:
            return json.loads(subprocess.check_output(["gh", *args], timeout=30))
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            if delay is None:
                raise
            print(f"GitHub read failed, retrying in {delay}s", flush=True)
            time.sleep(delay)


def check(repo, now):
    schedule = read_github(
        "api", "-H", "Accept: application/vnd.github.raw+json",
        f"repos/{repo}/contents/site/api/schedule.json?ref=account",
    )
    if not schedule.get("next_settlement") or not schedule.get("decided_session"):
        raise SystemExit("No completed decision in schedule.json. Check the account export.")
    due = timestamp(schedule["next_settlement"])
    print(f"{now.isoformat()} last decision {schedule['decided_session']}, due {due.isoformat()}")
    if now < due:
        return "current"

    # An independent check on the Mac can restore both schedules after inactivity.
    # Never override a deliberate pause by the repository owner.
    workflows = read_github("workflow", "list", "--all", "--repo", repo, "--json", "path,state")
    for workflow in workflows:
        path = workflow["path"]
        if path not in (".github/workflows/account.yml", ".github/workflows/watchdog.yml"):
            continue
        if workflow["state"] == "disabled_inactivity":
            subprocess.run(
                ["gh", "workflow", "enable", path.split("/")[-1], "--repo", repo],
                check=True, timeout=30,
            )
        elif path.endswith("/account.yml") and workflow["state"] != "active":
            raise SystemExit(f"Account workflow is {workflow['state']}. Check Actions settings.")

    runs = read_github(
        "run", "list", "--repo", repo, "--workflow", "account.yml",
        "--branch", "main", "--limit", "30", "--json", "createdAt,status",
    )
    if any(run["status"] != "completed" for run in runs):
        return "account already queued or running"

    # Even a green run can be a no-op. Allow recovery, but bound the number
    # of attempts during provider outages and let a new session start fresh.
    since = max(due, now - timedelta(hours=12))
    recent = [timestamp(run["createdAt"]) for run in runs]
    attempts = [created for created in recent if created >= since]
    if len(attempts) >= 3:
        raise SystemExit("Ledger still overdue after three attempts. Check account.yml logs.")
    if attempts and now - max(attempts) < timedelta(minutes=10):
        return "waiting for the previous attempt to propagate"

    # If the response is lost, the next tick checks GitHub before trying again.
    subprocess.run(
        ["gh", "workflow", "run", "account.yml", "--repo", repo, "--ref", "main"],
        check=True, timeout=30,
    )
    return f"dispatched account attempt {len(attempts) + 1}"


if __name__ == "__main__":
    print(check(os.environ["GITHUB_REPOSITORY"], datetime.now(timezone.utc)))
