#!/usr/bin/env bash
# Cài llmx từ binary build sẵn trên GitHub Releases.
# Dùng: curl -fsSL https://raw.githubusercontent.com/ninhlee99/llmx-proxy/main/scripts/install.sh | bash
set -euo pipefail

REPO="ninhlee99/llmx-proxy"
BIN_DIR="${LLMX_BIN_DIR:-$HOME/.local/bin}"
BIN="$BIN_DIR/llmx"

case "$(uname -s)-$(uname -m)" in
  Darwin-x86_64) ASSET="llmx-darwin-x86_64" ;;
  *)
    echo "Chưa có binary cho $(uname -s)-$(uname -m). Build từ mã nguồn: cargo install --path ." >&2
    exit 1 ;;
esac

URL="https://github.com/$REPO/releases/latest/download/$ASSET"
TMP="$(mktemp)"
trap 'rm -f "$TMP"' EXIT

echo "Tải $ASSET ..."
curl -fsSL --retry 3 "$URL" -o "$TMP"
mkdir -p "$BIN_DIR"
install -m 0755 "$TMP" "$BIN"
echo "Đã cài: $BIN"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Lưu ý: $BIN_DIR chưa có trong PATH. Thêm dòng này vào ~/.zshrc:"
     echo "  export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac

echo "Bước tiếp theo: llmx setup"
