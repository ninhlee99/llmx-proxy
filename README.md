# llmx

Pool tài khoản Claude, tự động switch khi chạm limit, có provider dự phòng, định tuyến task theo độ khó, và xem limit realtime + usage cho Claude Code, Codex, agy, gemini, opencode, cursor.

## Cài đặt

macOS (Intel):

```sh
curl -fsSL https://raw.githubusercontent.com/ninhlee99/llmx-proxy/main/scripts/install.sh | bash && ~/.local/bin/llmx setup
```

Thêm `~/.local/bin` vào `PATH` nếu chưa có, rồi login từng account Claude, kể cả account đang dùng: `llmx login claude <tên>`.

Cập nhật: `llmx update`. Gỡ: `llmx unsetup` (giữ lại config và account trong `~/.config/llmx`).

## Sử dụng

Mỗi lệnh có hai cách gọi, cùng cú pháp:

- Trong terminal: `llmx <lệnh>`
- Trong Claude Code: `/llmx <lệnh>`

### Account và profile

| Việc cần làm | Lệnh |
| --- | --- |
| Thêm hoặc login lại account Claude | `llmx login claude <tên>` |
| Login profile cho tool khác | `llmx login codex\|gemini\|agy\|opencode\|cursor <tên>` |
| Lưu login đang có thành profile (không login lại) | `llmx login codex <tên> --snapshot` |
| Đặt tên cho login đang có trước khi login profile mới | `llmx login codex <mới> --current-as <tên-cũ>` |
| Xem danh sách profile | `llmx profiles` |
| Xoá profile | `llmx logout <tool> <tên>` |

### Switch và usage

| Việc cần làm | Lệnh |
| --- | --- |
| Switch account Claude ngay trong phiên | `llmx sw <tên>` · `llmx sw next` |
| Switch profile của tool khác | `llmx sw codex <tên>` |
| Chọn account từ danh sách (Esc để đóng) | `/llmx sw` |
| Xem limit và usage mọi account (Esc để đóng, mở được cả khi agent đang chạy) | `llmx stats [5h\|1d\|7d\|30d\|all]` · `/llmx` |
| Switch account Claude khi dùng tới 90% limit (`llmx threshold` để xem) | `llmx threshold 90` |
| Xem / mở khoá account, key đang bị khoá | `llmx cooldown list` · `llmx cooldown clear [provider] [account]` |

### Provider dự phòng

| Việc cần làm | Lệnh |
| --- | --- |
| Thêm API key (một provider có thể có nhiều key) | `llmx api openrouter --api-key <key>` |
| Thêm endpoint tương thích OpenAI | `llmx api --endpoint <url> --provider <tên> --api-key <key>` |
| Dùng provider làm dự phòng theo độ khó (`easy\|medium\|hard`) | `llmx route set hard openrouter/<model>` |

Nhiều key trên một provider được xoay vòng: key hết lượt (429, hết quota ngày của Gemini, key sai) bị bỏ qua tới khi hồi lại, request chuyển ngay sang key kế tiếp, rồi sang provider kế tiếp trong `route`.

Khi ở trong Claude Code, đừng dán key thẳng vào lệnh vì model đọc được hội thoại. Dùng `--api-key -` (hỏi key ở dạng ẩn) hoặc `--api-key env:TEN_BIEN`.

### API cho app khác

Chạy cùng proxy, chỉ trên máy này. Dùng API-key provider, không dùng account Claude. Xem: http://127.0.0.1:8787/api/v1/doc

### Proxy

`setup` đã chạy proxy nền. Quản lý: `llmx serve status|stop|restart|logs`.

Khi mất mạng (gập máy, đổi Wi-Fi), request được giữ lại và tự gửi lại khi có mạng, không báo lỗi về phiên và không khoá account. Giới hạn thời gian chờ: `offline_wait_secs` trong `[server]` (mặc định `0` = chờ tới khi có mạng).
