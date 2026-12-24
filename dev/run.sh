#!/usr/bin/env bash
# 在开发容器中执行命令，例如：
#   dev/run.sh cargo build -p sub-adjust
#   dev/run.sh dev/screenshot.sh
# 资源上限可用 MEMORY / CPUS 环境变量调整。
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
exec podman run --rm -i \
    --memory="${MEMORY:-8g}" --cpus="${CPUS:-4}" \
    -v "$root":/work:Z \
    -v sub-adjust-cargo-registry:/usr/local/cargo/registry \
    -e CARGO_TARGET_DIR=/work/target/container \
    -e CARGO_BUILD_JOBS="${CPUS:-4}" \
    localhost/sub-adjust-dev "$@"
