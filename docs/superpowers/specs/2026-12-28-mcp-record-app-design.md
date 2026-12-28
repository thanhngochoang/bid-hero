# Quay màn hình BidHero qua MCP: thiết kế

Trạng thái: đã duyệt và cài đặt (2026-12-28). Nhánh: `feat/mcp-record-app`.

## Mục đích

AI agent gửi một script các bước. App BidHero đang mở tự chạy các bước đó với mock server,
tự chụp cửa sổ của mình và trả về một file WebP động. Không cần quyền Screen Recording của macOS.

Người dùng đã quyết: quay **app thật**, xuất **WebP**.
Các mục ghi *(đề xuất)* là lựa chọn của người viết, được duyệt cùng bản thiết kế.

## Các hướng đã cân nhắc

| Hướng | Đánh đổi | Kết quả |
|---|---|---|
| App thật tự chụp webview | Đúng app và workspace; cần kênh local giữa MCP và app | **Đã chọn** |
| UI giả lập trong Chrome chạy ẩn | Chạy được trên CI; cần Chrome, thiếu các tính năng chỉ có trong app | Loại |
| `getDisplayMedia` / ScreenCaptureKit | Quay được cả thanh tiêu đề; cần quyền quay màn hình | Loại, trái yêu cầu |

## Luồng chạy

```
Claude ── MCP tool record_app ──┐
                                ├─ Unix socket ─→ App BidHero ─→ chạy từng bước trên UI
Claude ── lệnh CLI record ──────┘                      ├─ chụp WKWebView theo nhịp
                                                       └─ ghép frame ─→ file .webp
```

## Các phần

1. **Chụp (`src-tauri`)**: `with_webview` + `WKWebView.takeSnapshot`, đổi sang RGBA.
   Mặc định 8 fps, rộng 1200 px, tối đa 60 giây *(đề xuất)*. Frame giống frame trước thì bỏ,
   chỉ kéo dài thời lượng.
2. **Mã hoá**: crate `webp-animation` 0.10 (MIT/Apache-2.0), nén lossy. Cần trình biên dịch C khi build.
   Mã hoá dần từng frame, không giữ toàn bộ frame thô trong RAM.
3. **Kênh local**: Unix socket trong thư mục cấu hình `bid-hero`, quyền `0600`, mỗi lần chỉ một bản quay.
   Mặc định **tắt**; bật bằng công tắc mới trong Settings. Khi đang quay, app hiện nhãn "Recording"
   ở thanh tiêu đề cửa sổ (nằm ngoài khung hình).
4. **Script**: danh sách bước có tên cố định, không nhận JavaScript hay CSS selector tuỳ ý:
   `open_request`, `set_url`, `set_body`, `select_tab`, `send`, `run_collection`, `set_theme`, `wait`.
   `send` và `run_collection` đợi có kết quả rồi mới sang bước sau.
5. **Mock**: app bật mock server cho workspace ở cổng trống. Khi đang quay, request HTTP được đổi
   host sang `127.0.0.1:<cổng>` lúc gửi; URL trên màn hình giữ nguyên. Request không phải HTTP
   và việc lấy token OAuth bị chặn, nên bản quay không chạm server thật.
   Mock mà người dùng đang chạy không bị tắt.
6. **MCP (`crates/mcp`)**: tool `record_app` nhận `steps`, `output_path` (tuỳ chọn), `fps`.
   Trả về đường dẫn file, thời lượng, dung lượng, kết quả từng bước. Bị chặn khi `--read-only`.
7. **CLI, không qua MCP** *(đề xuất)*: `bid-hero-mcp record script.json --out demo.webp`,
   dùng chung mã với tool `record_app`. Claude gọi được bằng Bash, không cần đăng ký MCP.

Ví dụ script:

```json
{
  "steps": [
    { "action": "open_request", "file": "users.http", "index": 0 },
    { "action": "send" },
    { "action": "select_tab", "tab": "headers" },
    { "action": "wait", "ms": 800 }
  ]
}
```

## Lỗi và dữ liệu

- App chưa mở, hoặc công tắc đang tắt: trả lỗi nói rõ cần làm gì.
- Một bước lỗi: dừng, vẫn lưu phần đã quay, báo bước nào lỗi.
- Không ghi đè file có sẵn. Mặc định lưu ở thư mục Downloads *(đề xuất)*.
- Script không lưu thay đổi vào file `.http`; quay xong trả lại request đang mở trước đó.
- Video có thể chứa dữ liệu đang hiện trên màn hình. Script không mở được cửa sổ sửa biến môi trường.

## Giới hạn

- Bản đầu chỉ hỗ trợ macOS. Windows và Linux trả lỗi "chưa hỗ trợ".
- Không quay thanh tiêu đề, hộp thoại hệ thống, con trỏ chuột, âm thanh.

## Kiểm chứng

- **Đã thử đầu tiên**: `takeSnapshot` mất khoảng 2-7 ms mỗi lần, kể cả khi cửa sổ bị che hoặc thu nhỏ.
  Khi đó WebKit hãm timer và dừng CSS transition, nên app giữ nhịp ở Rust và tắt transition lúc quay.
- Unit test: đọc script, đổi host sang mock, bỏ frame trùng, mã hoá WebP, `--read-only`, lỗi khi app tắt.
- Chạy thật: quay một script trên app, mở file WebP kiểm tra, trên máy chưa cấp quyền quay màn hình cho BidHero.
