#!/usr/bin/env bash
# 构建纯 Rust 零依赖 WebAssembly 模块 (qxg_gpx.wasm)。
#
# 用法:
#   ./scripts/build-wasm.sh
#
# 产物输出至: dist/wasm/qxg_gpx.wasm
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

echo "==> cargo build -p qxg-gpx --target wasm32-unknown-unknown --release"
cargo build -p qxg-gpx --target wasm32-unknown-unknown --release

mkdir -p dist/wasm
cp target/wasm32-unknown-unknown/release/qxg_gpx.wasm dist/wasm/qxg_gpx.wasm

echo "完成: dist/wasm/qxg_gpx.wasm"
ls -lh dist/wasm/qxg_gpx.wasm
