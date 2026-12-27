#!/usr/bin/env python3
"""Run tracked compute benchmarks on OneScript, bslco VM and bslco AOT."""

import argparse
import datetime
import os
import platform
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = ROOT / "benchmarks"
BENCHMARK_IDS = ["loops", "decimal", "strings", "collections", "calls", "io"]
BENCH_RE = re.compile(r"^BENCH ([A-Za-z0-9_-]+) ms=(\d+) result=(\S+)$")
BUILD_TIMEOUT_S = 300
RUN_TIMEOUT_S = 300


class BenchFailure(Exception):
    pass


def format_value(value):
    if isinstance(value, int):
        return str(value)
    if float(value).is_integer():
        return str(int(value))
    return f"{value:.1f}"


def format_ratio(numerator, denominator):
    if denominator == 0:
        return "—"
    return f"{numerator / denominator:.2f}x"


def fail(stage, bench_id, reason, stderr=None, stdout=None):
    message = f"benchmark {bench_id} failed [{stage}]: {reason}"
    if stdout:
        message += f"\nstdout:\n{stdout}"
    if stderr:
        message += f"\nstderr:\n{stderr}"
    raise BenchFailure(message)


def run_process(cmd, stage, bench_id, env, encoding, timeout):
    try:
        proc = subprocess.run(
            cmd,
            cwd=str(ROOT),
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=timeout,
        )
    except OSError as exc:
        fail(stage, bench_id, f"cannot start command {cmd!r}: {exc}")
    except subprocess.TimeoutExpired as exc:
        stdout = (exc.stdout or b"").decode(encoding, "replace")
        stderr = (exc.stderr or b"").decode(encoding, "replace")
        fail(
            stage,
            bench_id,
            f"timed out after {timeout} s: {cmd!r}",
            stderr=stderr,
            stdout=stdout,
        )
    stdout = proc.stdout.decode(encoding, "replace")
    stderr = proc.stderr.decode(encoding, "replace")
    if proc.returncode != 0:
        fail(
            stage,
            bench_id,
            f"exit code {proc.returncode} for command {cmd!r}",
            stderr=stderr,
            stdout=stdout,
        )
    return stdout, stderr


def parse_bench_line(bench_id, stdout, stderr, stage):
    lines = [line.rstrip("\r") for line in stdout.splitlines() if line.strip()]
    if len(lines) != 1:
        fail(
            stage,
            bench_id,
            f"expected exactly one BENCH line, got {len(lines)} line(s)",
            stderr=stderr,
            stdout=stdout,
        )
    match = BENCH_RE.match(lines[0])
    if match is None:
        fail(
            stage,
            bench_id,
            "output does not match 'BENCH <id> ms=<int> result=<token>'",
            stderr=stderr,
            stdout=stdout,
        )
    parsed_id, parsed_ms, parsed_result = match.group(1), int(match.group(2)), match.group(3)
    if parsed_id != bench_id:
        fail(
            stage,
            bench_id,
            f"reported benchmark id {parsed_id!r} does not match {bench_id!r}",
            stderr=stderr,
            stdout=stdout,
        )
    return parsed_ms, parsed_result


def measure_engine(stage, cmd, bench_id, env, iters):
    encoding = "cp866" if stage == "OneScript" else "utf-8"
    warmup_stdout, warmup_stderr = run_process(
        cmd, stage, bench_id, env, encoding, RUN_TIMEOUT_S
    )
    parse_bench_line(bench_id, warmup_stdout, warmup_stderr, stage)
    samples = []
    results = set()
    last_stderr = ""
    for _ in range(iters):
        stdout, stderr = run_process(cmd, stage, bench_id, env, encoding, RUN_TIMEOUT_S)
        ms, result = parse_bench_line(bench_id, stdout, stderr, stage)
        samples.append(ms)
        results.add(result)
        last_stderr = stderr
    if len(results) != 1:
        fail(
            stage,
            bench_id,
            f"inconsistent result tokens across runs: {sorted(results)}",
            stderr=last_stderr,
        )
    return statistics.median(samples), next(iter(results)), last_stderr


def build_markdown(rows, iters, oscript_arg, bslco_arg, build_total_ms, out_arg):
    today = datetime.date.today().isoformat()
    host = platform.node() or "unknown-host"
    system = f"{platform.system()} {platform.release()} ({platform.machine()})"
    python_version = platform.python_version()
    cmdline = [
        "python",
        "benchmarks/run_benchmarks.py",
        "--oscript",
        oscript_arg,
        "--bslco",
        bslco_arg,
        "--iters",
        str(iters),
    ]
    if out_arg:
        cmdline += ["--out", out_arg]

    lines = [f"# Вычислительные бенчмарки bslco vs OneScript ({today})", ""]
    lines.append("## Методика")
    lines.append("")
    lines.append(
        f"- Стенд: {host}, {system}, Python {python_version}. Release-сборки: "
        f"OneScript (`{oscript_arg}`) и bslco (`{bslco_arg}`); AOT-исполняемые файлы "
        "собраны командой `bslco build`."
    )
    lines.append(
        "- Внутренний тайминг скриптов: `ТекущаяУниверсальнаяДатаВМиллисекундах()`, "
        "целые миллисекунды; замер включает только нагрузку бенчмарка и исключает "
        "старт процесса и компиляцию/сборку AOT."
    )
    lines.append(
        f"- Для каждого движка (OneScript, bslco VM `bslco run`, bslco AOT) выполняется "
        f"1 прогревочный прогон и медиана {iters} измеренных прогонов из корня репозитория."
    )
    lines.append(
        "- Контроль результата: каждый движок печатает ровно одну ASCII-строку "
        "`BENCH <id> ms=<int> result=<token>`; токены `result` обязаны совпадать между "
        "движками и быть `ok`."
    )
    lines.append(
        "- Отношения — это отношение медиан времени (`AOT / VM` = время AOT / время VM, "
        "`VM / OneScript` = время VM / время OneScript и т.д.); значение меньше 1 означает, "
        "что числитель быстрее."
    )
    lines.append(
        "- Вывод OneScript декодируется как cp866, bslco VM и AOT — как UTF-8."
    )
    lines.append(f"- Команда: `{shlex.join(cmdline)}`")
    lines.append("")
    lines.append("## Результаты")
    lines.append("")
    lines.append(
        "| Бенчмарк | OneScript, мс | bslco VM, мс | bslco AOT, мс | AOT / VM | "
        "VM / OneScript | AOT / OneScript |"
    )
    lines.append("|---|---:|---:|---:|---:|---:|---:|")

    total_os = 0
    total_vm = 0
    total_aot = 0
    for row in rows:
        os_ms = row["OneScript"]
        vm_ms = row["bslco VM"]
        aot_ms = row["bslco AOT"]
        total_os += os_ms
        total_vm += vm_ms
        total_aot += aot_ms
        lines.append(
            f"| `{row['id']}` | {format_value(os_ms)} | {format_value(vm_ms)} | "
            f"{format_value(aot_ms)} | {format_ratio(aot_ms, vm_ms)} | "
            f"{format_ratio(vm_ms, os_ms)} | {format_ratio(aot_ms, os_ms)} |"
        )
    lines.append(
        f"| **Итого (сумма медиан)** | **{format_value(total_os)}** | **{format_value(total_vm)}** | "
        f"**{format_value(total_aot)}** | **{format_ratio(total_aot, total_vm)}** | "
        f"**{format_ratio(total_vm, total_os)}** | **{format_ratio(total_aot, total_os)}** |"
    )
    lines.append("")
    lines.append(
        f"Суммарное время сборки AOT (`bslco build`, {len(rows)} бенчмарков): "
        f"**{build_total_ms:.0f} мс** ({build_total_ms / 1000.0:.2f} с)."
    )
    lines.append("")
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Run tracked compute benchmarks on OneScript, bslco VM and bslco AOT."
    )
    parser.add_argument(
        "--oscript",
        help="path to oscript executable (falls back to OSCRIPT_EXE)",
    )
    parser.add_argument(
        "--bslco",
        help="path to bslco executable (default: target/release/bslco[.exe] in repo)",
    )
    parser.add_argument(
        "--iters",
        type=int,
        default=5,
        help="measured runs per engine after one warmup (default: 5)",
    )
    parser.add_argument(
        "--out",
        help="optional path to write the markdown report",
    )
    args = parser.parse_args(argv)

    if args.iters < 1:
        parser.error("--iters must be at least 1")

    oscript_arg = args.oscript or os.environ.get("OSCRIPT_EXE")
    if not oscript_arg:
        print(
            "error: --oscript <path> is required (or set OSCRIPT_EXE).\n"
            "example: python benchmarks/run_benchmarks.py "
            "--oscript C:/w/onescript/OneScript/src/oscript/bin/Release/net8.0/oscript.exe",
            file=sys.stderr,
        )
        return 2

    bslco_arg = args.bslco
    if not bslco_arg:
        exe_name = "bslco.exe" if os.name == "nt" else "bslco"
        bslco_arg = str(ROOT / "target" / "release" / exe_name)

    oscript_path = Path(oscript_arg)
    if not oscript_path.is_file():
        print(
            f"error: OneScript executable not found: {oscript_arg}\n"
            "pass --oscript <path> or set OSCRIPT_EXE to the oscript executable",
            file=sys.stderr,
        )
        return 2

    bslco_path = Path(bslco_arg)
    if not bslco_path.is_file():
        print(
            f"error: bslco executable not found: {bslco_arg}\n"
            "build it with: cargo build --release -p bsl-runtime && "
            "cargo build --release -p bsl-cli --bin bslco",
            file=sys.stderr,
        )
        return 2

    oscript_path = oscript_path.resolve()
    bslco_path = bslco_path.resolve()

    env = os.environ.copy()
    env.pop("BSLCO_GC_STRESS", None)
    exe_suffix = ".exe" if os.name == "nt" else ""

    rows = []
    build_total_ms = 0.0
    temp_dir = Path(tempfile.mkdtemp(prefix="bslco-bench-"))
    try:
        for bench_id in BENCHMARK_IDS:
            script = BENCH_DIR / f"{bench_id}.os"
            if not script.is_file():
                fail("runner", bench_id, f"missing benchmark script: {script}")
            exe = temp_dir / f"{bench_id}{exe_suffix}"

            build_cmd = [str(bslco_path), "build", str(script), "-o", str(exe)]
            build_start = time.perf_counter()
            run_process(build_cmd, "bslco build", bench_id, env, "utf-8", BUILD_TIMEOUT_S)
            build_ms = (time.perf_counter() - build_start) * 1000.0
            build_total_ms += build_ms
            if not exe.is_file():
                fail("bslco build", bench_id, f"build did not produce executable: {exe}")

            engines = [
                ("OneScript", [str(oscript_path), str(script)]),
                ("bslco VM", [str(bslco_path), "run", str(script)]),
                ("bslco AOT", [str(exe)]),
            ]
            measured = {}
            results = {}
            stderrs = {}
            for engine, cmd in engines:
                median_ms, result, stderr = measure_engine(
                    engine, cmd, bench_id, env, args.iters
                )
                measured[engine] = median_ms
                results[engine] = result
                stderrs[engine] = stderr

            if len(set(results.values())) != 1:
                detail = "; ".join(
                    f"{engine}: result={results[engine]!r}" for engine, _ in engines
                )
                stderr_text = "\n".join(
                    f"[{engine}] {stderrs[engine]}"
                    for engine, _ in engines
                    if stderrs[engine].strip()
                )
                fail("parity", bench_id, f"result mismatch across engines: {detail}", stderr=stderr_text)
            result = next(iter(results.values()))
            if result != "ok":
                stderr_text = "\n".join(
                    f"[{engine}] {stderrs[engine]}"
                    for engine, _ in engines
                    if stderrs[engine].strip()
                )
                fail("parity", bench_id, f"result={result!r}, expected 'ok'", stderr=stderr_text)

            rows.append({"id": bench_id, **measured})
    except BenchFailure as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    finally:
        shutil.rmtree(str(temp_dir), ignore_errors=True)

    markdown = build_markdown(
        rows,
        args.iters,
        oscript_arg,
        bslco_arg,
        build_total_ms,
        args.out,
    )
    sys.stdout.buffer.write(markdown.encode("utf-8"))
    sys.stdout.buffer.flush()
    if args.out:
        out_path = Path(args.out)
        if out_path.parent and str(out_path.parent) not in ("", "."):
            out_path.parent.mkdir(parents=True, exist_ok=True)
        with open(out_path, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(markdown)
    return 0


if __name__ == "__main__":
    sys.exit(main())
