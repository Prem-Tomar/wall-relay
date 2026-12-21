"""Run WallRelay's isolated native checks and collect machine-readable results."""
import argparse
import json
import os
import platform
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "target" / "regression"


def check(name, command):
    start = time.monotonic()
    print(f"Running {name}", flush=True)
    try:
        process = subprocess.run(
            command, cwd=ROOT, capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=1200, check=False,
            env={**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target")},
        )
        output = process.stdout + process.stderr
        ok = process.returncode == 0
    except (OSError, subprocess.TimeoutExpired) as error:
        output, ok = str(error), False
    (OUTPUT / f"{name}.log").write_text(output, encoding="utf-8")
    result = dict(check=name, seconds=round(time.monotonic() - start, 2))
    if name == "rust":
        match = re.search(r"test result: ok\. (\d+) passed", output)
        result["tests"] = int(match.group(1)) if match else 0
        ok &= result["tests"] > 0
    if name == "desktop":
        results = []
        for line in output.splitlines():
            if line.startswith("WALLRELAY_METRICS "):
                try:
                    results.append(json.loads(line.split(" ", 1)[1]))
                except ValueError:
                    ok = False
        result["renderers"] = results
        ok &= {r.get("renderer") for r in results if r.get("status") == "pass"} == {"software", "femtovg"}
    result["status"] = "pass" if ok else "fail"
    if not ok:
        print(output[-1800:], file=sys.stderr)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--unit-only", action="store_true", help="Skip graphical tests")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    report = dict(platform=platform.platform(), architecture=platform.machine(),
                  workload="Simulated displays and generated 8K photos", checks=[],
                  skipped=["Real wallpaper and display writes", "Login registration",
                           "Physical 8K output", "Physical hot-plug, brightness and HDR writes"])
    report["checks"].append(check("rust", ["cargo", "test", "--locked", "--release"]))
    if args.unit_only:
        report["skipped"].append("Graphical tests by request")
    elif sys.platform == "win32":
        shell = shutil.which("pwsh") or "powershell.exe"
        report["checks"].append(check("desktop", [shell, "-NoProfile", "-File", "scripts/test-windows.ps1"]))
    elif sys.platform == "darwin":
        report["checks"].append(check("desktop", ["/bin/sh", "scripts/test-desktop.sh"]))
    else:
        report["skipped"].append("No supported desktop backend")
    passed = all(c["status"] == "pass" for c in report["checks"])
    report["status"] = "pass" if passed else "fail"
    lines = [f"WallRelay on {report['platform']} ({report['architecture']})", report["workload"]]
    for c in report["checks"]:
        lines.append(f"{c['check']}  {c['status']}  {c['seconds']} s")
        for r in c.get("renderers", []):
            lines.append(f"  {r['renderer']}  {r['status']}  first preview {r['first_preview_ms']} ms"
                         f"  longest 300 ms timer interval {r['max_tick_ms']} ms"
                         f"  peak working set {r['peak_memory_bytes']} bytes")
    lines.append("Skipped  " + ", ".join(report["skipped"]))
    (OUTPUT / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    summary = "\n".join(lines)
    (OUTPUT / "summary.txt").write_text(summary + "\n", encoding="utf-8")
    print(summary)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
