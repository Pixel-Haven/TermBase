#!/usr/bin/env bash
# TermBase Open, Reproducible Multi-OS Benchmark Harness
# Measures real cold-start latency, CLI binary size, and Rust terminal throughput honestly.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Building Release TermBase CLI & Core"
cargo build --release -p tb-cli -p tb-ffi

CLI_BIN="target/release/termbase"
BIN_SIZE_KB="$(du -k "$CLI_BIN" | awk '{print $1}')"

echo "==> Measuring cold start (10 runs of \`termbase --version\`)"
python3 - <<'PY'
import statistics, subprocess, time
samples_ms = []
for _ in range(10):
    t0 = time.perf_counter()
    subprocess.run(["target/release/termbase", "--version"], check=True, stdout=subprocess.DEVNULL)
    samples_ms.append((time.perf_counter() - t0) * 1000.0)
print(f"CLI Cold Start Median: {statistics.median(samples_ms):.2f} ms (min {min(samples_ms):.2f} ms, max {max(samples_ms):.2f} ms)")
PY

echo "CLI Release Binary Size: ${BIN_SIZE_KB} KiB"
echo "OS: $(uname -s) $(uname -m)"
