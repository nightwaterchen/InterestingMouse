"""Run the Windows offscreen probes or compare two reports from the same machine."""

import argparse
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import uuid


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def build_test_binary(rust):
    args = [
        "cargo", "test", "--lib", "--release", "--locked", "--no-run", "--message-format=json"
    ]
    with subprocess.Popen(
        args, cwd=rust, stdout=subprocess.PIPE, text=True, encoding="utf-8"
    ) as cargo:
        executable = None
        for line in cargo.stdout:
            message = json.loads(line)
            if message.get("reason") == "compiler-message":
                print(message["message"].get("rendered") or message["message"]["message"])
            if (
                message.get("reason") == "compiler-artifact"
                and message["target"]["name"] == "interestingmouse_rs"
                and message["profile"]["test"]
                and message["executable"]
            ):
                executable = Path(message["executable"])
        if cargo.wait() != 0 or executable is None:
            raise SystemExit("Release test executable could not be built")
    return executable


def run_test(executable, rust, name, env):
    subprocess.run(
        [str(executable), name, "--ignored", "--nocapture", "--test-threads=1"],
        cwd=rust, env=env, check=True,
    )


def sample(rust, executable, token, use_menu):
    metrics = {}
    env = os.environ.copy()
    for name, test in (
        ("track", "media::widgets::transition_probe::cover_cluster_transition_timing"),
        ("click", "media::widgets::transition_probe::clicked_cover_transition_timing"),
    ):
        suffix = f"{token}-{name}"
        env["WIDGET_TRANSITION_SUFFIX"] = suffix
        run_test(executable, rust, test, env)
        report = read_json(rust / "target/probes/widget-transition" / suffix / "report.json")
        for case in report["cases"]:
            painted = case.get("paintOnlyTick") or case["tick"]
            metrics[f"cover.{name}.{case['bigSize']}.p95"] = painted["p95Ms"]
    if use_menu:
        env["MENU_REVIEW_PHASE"] = token
        run_test(executable, rust, "ui::review_tests::all_menu_pages_review", env)
        report = read_json(rust / "artifacts/menu-review-20261102" / token / "report.json")
        for entry in report:
            filename = entry["file"]
            for language in ("zh", "en"):
                if filename not in (f"gallery-{language}-200pct.png", f"gallery-{language}-2x.png"):
                    continue
                if "full_repaint_max_ms" in entry:
                    metrics[f"gallery.200.{language}.full_repaint.p95"] = entry.get(
                        "full_repaint_p95_ms", entry["full_repaint_max_ms"]
                    )
                    metrics[f"gallery.200.{language}.stable.p50"] = entry["stable_scene_median_ms"]
    return metrics


def run(args):
    if os.name != "nt":
        raise SystemExit("InterestingMouse performance probes require Windows")
    if args.runs < 1:
        raise SystemExit("Use at least one run")
    repo = args.repo.resolve()
    rust = repo / "rust"
    executable = args.exe.resolve() if args.exe else build_test_binary(rust)
    token = f"perf-{uuid.uuid4().hex[:12]}"
    samples = {}
    for index in range(args.runs):
        for name, duration in sample(rust, executable, f"{token}-{index}", not args.skip_menu).items():
            samples.setdefault(name, []).append(duration)
    if args.smoke_seconds is not None:
        if not math.isfinite(args.smoke_seconds) or args.smoke_seconds <= 0:
            raise SystemExit("Use a positive smoke duration")
        smoke_dir = args.output.resolve().parent / f"{token}-smoke"
        smoke_dir.mkdir(parents=True)
        smoke_report = smoke_dir / "report.json"
        subprocess.run(
            [
                "cargo", "run", "--example", "migration_checks", "--release", "--locked", "--",
                "--no-pointer", "--smoke", str(args.smoke_seconds), "--data-dir", str(smoke_dir),
                "--smoke-report", str(smoke_report),
            ],
            cwd=rust, check=True,
        )
        samples["smoke.elapsed"] = [read_json(smoke_report)["elapsed_ms"]]
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
    report = {
        "schema": 1,
        "revision": revision,
        "platform": platform.platform(),
        "logical_cpus": os.cpu_count(),
        "runs": args.runs,
        "metrics": {
            name: {"unit": "ms", "samples": values, "median_ms": statistics.median(values)}
            for name, values in sorted(samples.items())
        },
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


def compare(args):
    baseline, current = [read_json(path) for path in (args.baseline, args.current)]
    if baseline["schema"] != 1 or current["schema"] != 1:
        raise SystemExit("Unsupported report schema")
    previous, latest = baseline["metrics"], current["metrics"]
    required = {"cover.track.568.p95", "cover.click.568.p95"}
    if not required <= (previous.keys() & latest.keys()):
        raise SystemExit("Missing 568 px cover-transition measurements")
    failed = False
    for name in sorted(previous.keys() | latest.keys()):
        if name not in previous or name not in latest:
            print(f"SKIP {name} has no matching baseline or candidate measurement")
            continue
        before = previous[name]["median_ms"]
        after = latest[name]["median_ms"]
        # Give tiny renderer samples a 1 ms absolute allowance for runner jitter.
        regression = name.endswith(".p95") and after - before > max(1.0, before * 0.15)
        print(f"{'FAIL' if regression else 'OK'} {name} {before:.3f} -> {after:.3f} ms")
        failed |= regression
    if failed:
        raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(required=True)
    runner = sub.add_parser("run")
    runner.add_argument("--repo", type=Path, required=True)
    runner.add_argument("--output", type=Path, required=True)
    runner.add_argument("--exe", type=Path)
    runner.add_argument("--runs", type=int, default=3)
    runner.add_argument("--skip-menu", action="store_true")
    runner.add_argument("--smoke-seconds", type=float)
    runner.set_defaults(action=run)
    comparison = sub.add_parser("compare")
    comparison.add_argument("baseline", type=Path)
    comparison.add_argument("current", type=Path)
    comparison.set_defaults(action=compare)
    args = parser.parse_args()
    args.action(args)


if __name__ == "__main__":
    main()
