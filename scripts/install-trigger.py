"""Install the paper account watchdog for the logged-in macOS user."""

import os
from pathlib import Path
import plistlib
import shutil
import subprocess


LABEL = "org.paper-trader.trigger"
HOME = Path.home()
PLIST = HOME / "Library" / "LaunchAgents" / f"{LABEL}.plist"
INSTALL = HOME / "Library" / "Application Support" / "paper-trader"
LOG = HOME / "Library" / "Logs" / "paper-trader-trigger.log"
DOMAIN = f"gui/{os.getuid()}"


def install():
    gh = shutil.which("gh")
    if not gh:
        raise SystemExit("Install and authenticate the GitHub CLI first.")
    repo = "mansoor-mamnoon/paper-trader"
    subprocess.run([gh, "api", f"repos/{repo}/actions/workflows/account.yml"],
                   check=True, stdout=subprocess.DEVNULL)
    for directory in (INSTALL, PLIST.parent, LOG.parent):
        directory.mkdir(parents=True, exist_ok=True)
    # A checkout or branch change should never change the program launchd runs.
    script = INSTALL / "watchdog.py"
    agent = {
        "Label": LABEL,
        "ProgramArguments": ["/usr/bin/python3", "-u", str(script)],
        "EnvironmentVariables": {
            "GITHUB_REPOSITORY": repo,
            "PATH": f"{Path(gh).parent}:/usr/bin:/bin:/usr/sbin:/sbin",
        },
        # Missed calendar events coalesce on wake. Interval timers can be skipped.
        "StartCalendarInterval": [{"Minute": m} for m in range(1, 60, 10)],
        "RunAtLoad": True,
        "ProcessType": "Background",
        "StandardOutPath": str(LOG),
        "StandardErrorPath": str(LOG),
    }
    staged = INSTALL / "agent.plist"
    staged.write_bytes(plistlib.dumps(agent))
    subprocess.run(["plutil", "-lint", str(staged)], check=True)
    backup = INSTALL / "previous.plist"
    if PLIST.exists() and not backup.exists():
        shutil.copyfile(PLIST, backup)
    target = f"{DOMAIN}/{LABEL}"
    if subprocess.run(["launchctl", "print", target], capture_output=True).returncode == 0:
        subprocess.run(["launchctl", "bootout", target], check=True)
    shutil.copyfile(Path(__file__).with_name("watchdog.py"), script)
    staged.replace(PLIST)
    subprocess.run(["launchctl", "bootstrap", DOMAIN, str(PLIST)], check=True)
    print(f"Installed {LABEL}. Logs at {LOG}")


if __name__ == "__main__":
    install()
