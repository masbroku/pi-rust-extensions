"""Compare the native RTK release with an unpacked npm extension on Linux.

Run from the repo root with pi and rtk on PATH. Use yannelli/pi-agent-bench
at 8d7ce12 for the same RPC driver and loopback provider. Example:

    cargo build --release --locked -p pi-rust-ext --bin pi-rust-ext-extra
    mkdir -p target/rtk-npm
    npm pack --ignore-scripts pi-rtk-optimizer@0.9.0 --pack-destination target/rtk-npm
    tar -xf target/rtk-npm/*.tgz -C target/rtk-npm
    PYTHONPATH=../pi-agent-bench python3 scripts/bench-rtk.py target/rtk-npm/package
"""

import argparse
import json
import shutil
import signal
import subprocess
import tempfile
from pathlib import Path
from statistics import median
from time import perf_counter_ns

from pi_agent_bench.provider import provider
from pi_agent_bench.session import alarm, configure, project, prompt, receive, send
from pi_agent_bench.suites import Call, Suite, Task, results

API = "openai-completions"


def task(name, command, expected):
    call = Call(name, "bash", {"command": command}, expected)
    return Task(name, f"Run {command}", ((call,),), "done")


SUITE = Suite("rtk", (
    task("first_ls", "ls -la", "normalize.sh"),
    task("ansi_log", "sh print.sh", "case=0001"),
    task("repeat_ls", "ls -la", "normalize.sh"),
))


def run(pi, rtk, package):
    with tempfile.TemporaryDirectory() as tmp, provider(API, SUITE) as (url, requests):
        root = Path(tmp)
        work = project(root)
        (work / "print.sh").write_text("cat build.log\n")
        env = configure(root, None, (), API, url)
        env.update(PATH=f"{rtk.parent}:/usr/bin:/bin", RTK_DB_PATH=str(root / "history.db"))
        settings = root / "agent/settings.json"
        config = json.loads(settings.read_text())
        if package.is_file():
            # Match the npm limit rather than benchmarking different amounts of retained output.
            (root / "agent/ext").mkdir(exist_ok=True)
            (root / "agent/ext/rtk.json").write_text(json.dumps({"outputCompaction": {"truncate": {"maxChars": 12_000}}}))
            native = {"command": str(package), "args": ["rtk"]}
            package = root / "pkg"
            package.mkdir()
            (package / "package.json").write_text(json.dumps({"name": "bench", "pi": {"native": [native]}}))
        config["packages"] = [str(package)]
        settings.write_text(json.dumps(config))
        start = perf_counter_ns()
        with subprocess.Popen([pi, "--mode", "rpc", "--no-session"], cwd=work, env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                signal.alarm(30)
                send(proc, type="get_state", id="ready")
                while receive(proc).get("id") != "ready":
                    pass
                times = {"startup": (perf_counter_ns() - start) / 1e6}
                for step in SUITE.tasks:
                    times[step.name] = prompt(proc, step, requests, work)["ms"]
                    text = results(requests[-1]["messages"])[step.name]
                    if step.name == "ansi_log":
                        if "\x1b" in text or len(text) != 12_000:
                            raise RuntimeError(f"Expected 12,000 clean characters, got {len(text)}")
                    elif "-rw-" in text:
                        raise RuntimeError(f"Expected RTK ls output, got {text[:200]}")
                proc.stdin.close()
                if proc.wait(timeout=10):
                    raise RuntimeError(f"Pi exited with {proc.returncode}")
                return times
            finally:
                signal.alarm(0)
                if proc.poll() is None:
                    proc.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("npm", type=Path, help="unpacked pi-rtk-optimizer package directory")
    parser.add_argument("--rounds", type=int, default=30)
    args = parser.parse_args()
    pi, rtk = shutil.which("pi"), shutil.which("rtk")
    native = Path("target/release/pi-rust-ext-extra").resolve()
    if not pi or not rtk or not native.is_file() or not (args.npm / "package.json").is_file() or args.rounds < 1:
        parser.error("Check pi, rtk, the release build, the npm directory and the round count")
    signal.signal(signal.SIGALRM, alarm)
    packages = [("npm", args.npm.resolve()), ("native", native)]
    samples = {label: [] for label, _ in packages}
    for i in range(-2, args.rounds):
        for label, path in packages:
            times = run(pi, Path(rtk), path)
            if i >= 0:
                samples[label].append(times)
        packages.reverse()
    for label, rows in samples.items():
        medians = {k: round(median(r[k] for r in rows), 3) for k in rows[0]}
        print(json.dumps({"extension": label, "rounds": len(rows), "median_ms": medians}))


if __name__ == "__main__":
    main()
