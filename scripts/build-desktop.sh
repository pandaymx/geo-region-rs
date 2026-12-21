#!/usr/bin/env bash
# 构建桌面端产物: C 动态/静态库 (libqxg) + JNI 库 (libqxg_jni) + CLI (qxg)。
#
# 用法:
#   ./scripts/build-desktop.sh                 # 当前平台 (linux-x86_64)
#   ./scripts/build-desktop.sh --target aarch64-unknown-linux-gnu   # 交叉编译 (需对应 linker)
#
# 产物按 dist/desktop/<platform>/ 组织。
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --target) TARGET="$2"; shift 2 ;;
    *) echo "未知参数: $1" >&2; exit 1 ;;
  esac
done

cd "$REPO_ROOT"

if [[ -z "$TARGET" ]]; then
  HOST="$(rustc -vV | awk '/^host:/ {print $2}')"
  TARGET="$HOST"
fi

echo "==> cargo build --release --target $TARGET"
cargo build -p qxg-ffi -p qxg-jni -p qxg-cli --release --target "$TARGET"

# 同时同步一份到 target/release 以便 Gradle smoke 默认 java.library.path 直接定位
mkdir -p "target/release"
for f in \
  "target/$TARGET/release/libqxg.so" \
  "target/$TARGET/release/libqxg.a" \
  "target/$TARGET/release/libqxg_jni.so" \
  "target/$TARGET/release/qxg"; do
  [[ -f "$f" ]] && cp "$f" "target/release/"
done

# 平台名归一: 用惯用名组织产物目录
case "$TARGET" in
  x86_64-unknown-linux-gnu) plat="linux-x86_64" ;;
  aarch64-unknown-linux-gnu) plat="linux-aarch64" ;;
  x86_64-apple-darwin) plat="macos-x86_64" ;;
  aarch64-apple-darwin) plat="macos-aarch64" ;;
  x86_64-pc-windows-msvc|x86_64-pc-windows-gnu) plat="windows-x86_64" ;;
  *) plat="$TARGET" ;;
esac

dest="dist/desktop/$plat"
mkdir -p "$dest"
for f in \
  "target/$TARGET/release/libqxg.so" \
  "target/$TARGET/release/libqxg.a" \
  "target/$TARGET/release/libqxg_jni.so" \
  "target/$TARGET/release/qxg"; do
  [[ -f "$f" ]] && cp "$f" "$dest/"
done
# Windows 产物名不同
for f in qxg.dll qxg_jni.dll qxg.exe; do
  [[ -f "target/$TARGET/release/$f" ]] && cp "target/$TARGET/release/$f" "$dest/"
done
# macOS 动态库后缀
for f in libqxg.dylib libqxg_jni.dylib; do
  [[ -f "target/$TARGET/release/$f" ]] && cp "target/$TARGET/release/$f" "$dest/"
done

echo "完成: $dest"
ls -la "$dest"
