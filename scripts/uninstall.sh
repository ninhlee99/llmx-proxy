#!/usr/bin/env bash
# Gỡ llmx: chạy `llmx unsetup` (daemon, hook, ANTHROPIC_BASE_URL, plugin) rồi xoá binary do install.sh cài.
# Config, account và lịch sử trong ~/.config/llmx được giữ lại.
set -euo pipefail

BIN_DIR="${LLMX_BIN_DIR:-$HOME/.local/bin}"
BIN="$BIN_DIR/llmx"

if [ -x "$BIN" ]; then
  echo "Gỡ cấu hình llmx ..."
  "$BIN" unsetup || echo "Cảnh báo: llmx unsetup thất bại, kiểm tra thủ công." >&2
  rm -f "$BIN"
  echo "Đã xoá binary: $BIN"
else
  echo "Không tìm thấy $BIN, không có gì để xoá."
fi

echo "Config vẫn còn ở ~/.config/llmx. Xoá tay nếu không cần: rm -rf ~/.config/llmx"
