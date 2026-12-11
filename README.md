# llmx

Pool tài khoản Claude, tự động switch khi chạm limit, có provider dự phòng, định tuyến task theo độ khó, và dashboard usage cho Claude Code, Codex, agy, gemini, opencode, cursor.

Mỗi lệnh có hai cách gọi, cùng cú pháp:

- Trong terminal: `llmx <lệnh>`
- Trong Claude Code: `/llmx <lệnh>`

## Cài đặt

Cài bằng một lệnh, chỉ tải về một file binary đã build sẵn (macOS, Intel):

```sh
mkdir -p ~/.local/bin && curl -fsSL https://github.com/ninhlee99/llmx-proxy/releases/latest/download/llmx-darwin-x86_64 -o ~/.local/bin/llmx && chmod +x ~/.local/bin/llmx
```

Đảm bảo `~/.local/bin` có trong `PATH`, rồi chạy:

```sh
llmx setup               # daemon (launchd), hook, ANTHROPIC_BASE_URL, plugin /llmx
llmx login claude --profile <tên>   # chạy cho từng account, kể cả account đang dùng
```

Muốn build từ mã nguồn thay vì tải binary:

```sh
cargo install --path .   # setup từ chối chạy binary nằm trong target/, nên cần cài vào PATH
```

Khi pool đã có account, login trong Keychain của Claude Code không còn được dùng để gọi model nữa.

## Hạn chế

- Fallback sang provider tương thích OpenAI sẽ mất advisor, thinking và server tools. Switch giữa các account Claude thì giữ nguyên tất cả.
- Mỗi lần đổi account là mất prompt cache.
- Dùng nhiều subscription cho một người có thể trái với điều khoản của Anthropic, nên có rủi ro bị khoá account. Bạn tự cân nhắc.

`llmx unsetup` gỡ tất cả. Config, account và lịch sử được giữ lại trong `~/.config/llmx`.

Hoặc dùng script: `curl -fsSL https://raw.githubusercontent.com/ninhlee99/llmx-proxy/main/scripts/install.sh | bash` để cài, và `bash scripts/uninstall.sh` để gỡ (chỉ xoá binary trong `~/.local/bin`).

## Lệnh chính

| Việc cần làm | Lệnh |
| --- | --- |
| Thêm account Claude (chạy `claude setup-token` chính thức, token lưu trong Keychain) | `llmx login claude --profile work` |
| Login profile cho tool khác | `llmx login codex\|gemini\|agy\|opencode\|cursor --profile <tên>` |
| Lưu login đang có thành profile (không login lại) | `llmx login codex --profile <tên> --snapshot` |
| Login lại profile đã có (gọi `login` với tên cũ; login mới thành công mới thay bản cũ) | `llmx login claude --profile work` |
| Cập nhật lên bản mới nhất (`--check` chỉ kiểm tra) | `llmx update` |
| Tự cập nhật mỗi ngày lúc 12:00 (launchd; `llmx unsetup` tắt) | `llmx setup --auto-update` |
| Xoá profile | `llmx logout claude ninz` · `llmx logout codex <tên>` |
| Đặt tên cho login đang có trước khi login profile mới (không truyền thì hỏi, mặc định `default`) | `llmx login codex --profile <mới> --current-as <tên-cũ>` |
| Switch tay ngay trong phiên (không cần restart) | `llmx sw <profile>` · `llmx sw next` · `llmx sw codex <profile>` |
| Chọn account từ danh sách (Esc để đóng) | `/llmx sw` |
| Limit của các account (account active hiện đầu tiên) | `/usage` |
| Dashboard usage (full màn hình, Esc để đóng) | `llmx dash` · `/llmx dash [5h\|1d\|7d\|30d\|all]` |
| Thêm API key (một provider có thể có nhiều key) | `llmx api openrouter --api-key <key>` · `llmx api --endpoint <url> --provider <tên> --api-key <key>` |
| Provider dự phòng theo độ khó | `llmx route set hard anthropic/claude-opus-5-5 openrouter/<model>` |
| Ngưỡng switch | `llmx limit threshold claude 0.9` |
| Endpoint API cho app khác | `llmx endpoint enable` · `llmx endpoint info` |
| Chạy proxy nền | `llmx serve --daemon` |
| Chạy proxy foreground | `llmx serve` |
| Quản lý proxy nền | `llmx serve stop\|status\|restart\|install\|uninstall\|logs` |
| Giao task cho agent phù hợp | `llmx run "<task>"` |

Lệnh gõ trong Claude Code nằm lại trong hội thoại, và model đọc được. Vì vậy, khi ở trong Claude Code, dùng `--api-key -` (llmx hỏi key ở dạng ẩn) hoặc `--api-key env:TEN_BIEN`, hoặc chạy `llmx api` trong terminal.

## Cách auto-switch hoạt động

- Claude Code gọi proxy (`127.0.0.1:8787`). Request được chuyển đi nguyên vẹn từng byte: model, advisor, betas, thinking đều giữ nguyên. Proxy chỉ đổi credential sang account đang active.
- Mỗi lúc chỉ dùng một account, và giữ nguyên account đó cho tới khi nó bị limit.
- Account bị khoá tới giờ reset trong hai trường hợp: upstream trả 429, hoặc header `anthropic-ratelimit-unified-*-utilization` vượt ngưỡng. Trong lúc bị khoá, proxy không gửi request nào tới account đó. Request đang chạy được retry ngay bằng account kế tiếp, rồi tới chuỗi fallback.
- Nếu không còn chỗ nào để chuyển, request vẫn đi tới account đang dùng. llmx không bao giờ tự chặn Claude Code.
- `/usage`: Claude Code lấy usage trực tiếp từ login của chính nó, không đi qua proxy. Vì vậy khi pool có account, plugin trả lời `/usage` bằng limit của từng account trong pool, account đang active hiện đầu tiên. `/usage login` vẫn mở `/usage` gốc của Claude.
- Account subscription chỉ phục vụ request của Claude Code, không bao giờ phục vụ endpoint API ngoài.

## Cấu trúc mã

```
src/
  cli/           cú pháp lệnh + mỗi nhóm lệnh một file
  proxy/         app, origin, routing, limits, forward, record, pipe, response,
                 messages, openai, passthrough, usage, tests
  translate/     Anthropic <-> OpenAI (request, response, stream, sse, usage)
  accounts/      claude (pool), profiles (tool khác), tools (bảng thông tin từng CLI)
  daemon/        health, pid, launchd
  integrations/  prompt_hook, claude_hook, claude_env, claude_plugin, slash
  stats/         build + plain
  store/         SQLite + keys (tên các khoá kv dùng chung)
  util/          fmt, tty, claude_settings (dùng chung)
integrations/claude-code/llmx/   plugin /llmx (commands/, panes/, lib/)
```

## Kiểm thử

```sh
cargo test                                          # 20 test, có test proxy với upstream giả
claude plugin test integrations/claude-code/llmx    # 5 test của plugin
```
