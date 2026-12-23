#!/bin/bash
# 本机签名并安装正式版，应用仍在运行时停止安装。
set -euo pipefail
cd "$(dirname "$0")"
source scripts/native-xcode.sh
bash scripts/native.sh check-build
if [[ -f .env ]]; then
  set -a
  source .env
  set +a
fi
exec python3 -B scripts/native-package.py release --install "$@"
