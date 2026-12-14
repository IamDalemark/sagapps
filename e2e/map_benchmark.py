#!/usr/bin/env python3
"""Collect on-device measurements from the opt-in Sagapps Mapbox render probe."""

import argparse
import json
import math
import re
import statistics
import subprocess
import time

APP = "ph.sagapps.pilot"
RENDER_MARKER = re.compile(r"SagappsA06 overlay_ms=(\d+)\b")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True, help="Android device ID from adb devices")
    parser.add_argument("--adb", default="adb")
    parser.add_argument("--trials", default=30, type=int)
    args = parser.parse_args()
    if args.trials < 30:
        parser.error("A06 requires at least 30 measured trials")

    def adb(*command):
        return subprocess.check_output(
            [args.adb, "-s", args.serial, *command], text=True, timeout=25
        ).strip()

    def trial():
        adb("shell", "am", "force-stop", APP)
        launch = adb("shell", "am", "start", "-W", "-n", f"{APP}/.MainActivity")
        if "Status: ok" not in launch:
            raise RuntimeError("Sagapps did not launch")
        deadline = time.monotonic() + 20
        pid = adb("shell", "pidof", "-s", APP)
        if not pid.isdecimal():
            raise RuntimeError("Sagapps did not start a process")
        while time.monotonic() < deadline:
            log = adb("logcat", "-d", f"--pid={pid}", "-s", "ReactNativeJS:I")
            match = RENDER_MARKER.search(log)
            if match:
                return int(match[1])
            time.sleep(0.25)
        return None

    print(json.dumps({
        "model": adb("shell", "getprop", "ro.product.model"),
        "android": adb("shell", "getprop", "ro.build.version.release"),
        "requested_trials": args.trials,
    }), flush=True)
    warmup = trial()
    print(json.dumps({"warmup_ms": warmup}), flush=True)
    if warmup is None:
        raise SystemExit("Warm-up rendered no measurable overlay. Check the build, fixture, and network.")

    measured = []
    for index in range(1, args.trials + 1):
        duration = trial()
        print(json.dumps({"trial": index, "overlay_ms": duration}), flush=True)
        if duration is not None:
            measured.append(duration)

    if len(measured) != args.trials:
        raise SystemExit(f"Incomplete benchmark. {args.trials - len(measured)} trials timed out.")
    p95 = sorted(measured)[math.ceil(0.95 * len(measured)) - 1]
    print(json.dumps({
        "median_ms": statistics.median(measured),
        "p95_ms": p95,
        "max_ms": max(measured),
        "passed": p95 <= 3000,
    }), flush=True)
    return 0 if p95 <= 3000 else 1


if __name__ == "__main__":
    raise SystemExit(main())
