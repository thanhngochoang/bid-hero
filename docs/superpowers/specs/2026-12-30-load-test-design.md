# Load test trong BidHero: thiết kế

Trạng thái: đã duyệt (2026-12-30). Nhánh: `feat/load-test`.

## Mục đích

Từ request hoặc collection `.http` sẵn có, biết API chịu được bao nhiêu người dùng cùng lúc:
số request/giây, thời gian phản hồi, tỉ lệ lỗi. Không phải viết script, không cần cài thêm gì.
Dùng được trong CI nhờ mã thoát.

**Các bước:** (1) lõi, CLI và MCP; (2) màn hình trong app; (3) chạy script `> {% %}` khi load
test. Bước 3 chưa thiết kế ở đây.

**Không làm:** chạy hay xuất script k6; tạo tải từ nhiều máy; load test WebSocket, SSE, MQTT, gRPC.

## Các hướng đã cân nhắc

| Hướng | Đánh đổi | Kết quả |
|---|---|---|
| Bộ load test riêng trong `core`, dùng lại phần đọc `.http`, biến và xác thực | Phải tách phần gửi request hiện có; số liệu đúng, app và CLI dùng chung | **Chọn** |
| Cho Collection Runner chạy song song | Ít việc nhất; đo sai, vì mỗi request mở kết nối mới và đọc lại file môi trường | Loại |
| Gọi công cụ load test bên ngoài | Mạnh hơn; người dùng phải cài thêm và viết script | Loại |

## Cách dùng

### Trong file `.http`

Kịch bản chính là file `.http`: biến `{{ }}`, `# @extract`, `# @assert` như hiện nay, thêm
`# @load` ở đầu file, trước request đầu tiên.

```http
@baseUrl = http://localhost:3000
# @load users = 50
# @load duration = 60s
# @load max-p95 = {{maxP95}}

### Login
POST {{baseUrl}}/login
# @extract token = json.token

{"email": "user{{$user}}@test.local", "password": "{{password}}"}

### Create order
POST {{baseUrl}}/orders
Authorization: Bearer {{token}}
# @assert status == 201

{"id": "{{$uuid}}", "note": "loop {{$loop}}"}
```

- `# @load` nhận: `users`, `duration`, `ramp`, `timeout`, `max-p95`, `max-errors`. Tên lạ hoặc giá
  trị sai thì báo lỗi. Giá trị dùng được `{{ }}`, nên mỗi môi trường đặt được mức riêng.
- Tuỳ chọn trên dòng lệnh thắng `# @load`.
- `allow-host` không khai báo được trong file: file lấy từ Git về không được tự cho phép bắn tải.
- Biến mới, chỉ có khi load test: `{{$user}}` là số thứ tự người dùng ảo (từ 1), `{{$loop}}` là số
  thứ tự vòng của người dùng đó (từ 1).
- Còn `{{ }}` nào không có giá trị thì request đó tính là lỗi và không gửi đi.
- Không có vòng lặp hay điều kiện if trong file.

### Dòng lệnh

```bash
bid-hero-mcp load orders.http --users 50 --duration 60s --ramp 10s --env staging \
  --allow-host api.staging.example.com --max-p95 500
```

| Tuỳ chọn | Mặc định | Giới hạn |
|---|---|---|
| `--index <n>` | cả file, chạy lần lượt từng request | |
| `--users <n>` | 10 | 1 đến 500 |
| `--duration <s>`, không tính ramp | 30s | tối đa 10 phút |
| `--ramp <s>`: tăng dần số người dùng | 0s | tối đa 5 phút |
| `--timeout <s>` cho mỗi request | 30s | 1 đến 60s |
| `--max-p95 <ms>` | không đặt | |
| `--max-errors <phần trăm>` | 1 | 0 đến 100 |
| `--allow-host <host>`, lặp lại được | chỉ máy này | |
| `--json` | bảng dễ đọc | |

Kết quả mẫu (số minh hoạ):

```
orders.http   50 users   60 s

Requests   14,820   (247/s)
Failed         31   (0.21%)   500: 28   timeout: 3
Time (ms)     p50 142   p95 388   p99 611   max 1,204

  Request          Count   Failed   p50   p95
  Login            4,940        0    88   141
  List orders      4,940        3   160   402
  Create order     4,940       28   171   455

PASS   p95 388 <= 500   errors 0.21% <= 1%
```

Tiến độ in ra stderr mỗi giây. Mã thoát: 0 đạt, 1 không đạt ngưỡng hoặc không chạy được, 2 sai
cú pháp. Ctrl+C dừng sớm, vẫn in kết quả và thoát mã 1.

### MCP (bước 1)

Công cụ `load_test` nhận `rel_file`, `request_index`, `active_env`, `workspace_path`, `users`,
`duration_s`, `ramp_s`, `max_p95_ms`, `max_errors_percent`. Chạy xong mới trả lời, bằng cùng JSON
với `--json`: đạt hay không, số liệu chung, số liệu từng request, các loại lỗi. Không trả nội dung
phản hồi.

- Ramp cộng thời gian chạy tối đa 60 giây, 100 người dùng. Server MCP xử lý từng lệnh một, nên
  lượt dài sẽ chặn các công cụ khác và dễ quá thời gian chờ của agent. Cần dài hơn thì dùng CLI.
- Host khác localhost phải do người dùng khai trong cấu hình MCP, bằng biến môi trường
  `BIDHERO_LOAD_HOSTS=api.staging.example.com`. Agent không tự thêm được qua tham số; bị chặn
  thì câu trả lời nói rõ cách khai.

### Màn hình trong app (bước 2)

Mở từ menu chuột phải của collection hoặc request: **Load test**.

```
+- Load test: orders.http ------------------------------ x -+
| Users [50]  Duration [60 s]  Ramp [10 s]   Env: staging   |
| Fail when  p95 over [500] ms   errors over [1] %          |
|                              [Save to file]  [Start]      |
+-----------------------------------------------------------+
| 247 req/s     p95 388 ms     0.21% failed     32 / 60 s   |
| Requests/s  (biểu đồ đường)                               |
| p95, ms     (biểu đồ đường, có vạch ngưỡng 500)           |
+-----------------------------------------------------------+
| Request          Count   Failed   p50   p95               |
| Create order     4,940       28   171   455               |
+-----------------------------------------------------------+
```

- Ô nhập điền sẵn từ `# @load`. **Save to file** ghi ngược lại vào file `.http`.
- Khi chạy, **Start** thành **Stop**; số liệu cập nhật mỗi giây. Xong thì hiện PASS hoặc FAIL và lý do.
- Host không phải localhost: hộp thoại của hệ điều hành hỏi trước mỗi lượt, ghi rõ host, số người
  dùng và thời gian. Agent điều khiển app không bấm được hộp thoại này.
- Có thay đổi chưa lưu thì hỏi lưu trước, vì load test chạy bản đã lưu trên đĩa.
- Mỗi lúc một lượt. Đóng cửa sổ load test thì dừng. Không chạy được khi đang quay phim.
- Nút có mã điều khiển (`load.start`, `load.stop`...). Biểu đồ vẽ bằng SVG, không thêm thư viện.
- Chưa có: lưu lịch sử và so sánh các lượt.

## Cách chạy

1. Mỗi người dùng ảo chạy lần lượt các request trong file rồi lặp lại, không nghỉ giữa các lần.
   Biến lấy bằng `# @extract` là của riêng từng người dùng, và bắt đầu lại ở mỗi vòng.
2. Request thất bại theo đúng quy tắc của Collection Runner: không có phản hồi, status từ 400,
   hoặc `# @assert` sai. **Khác Collection Runner:** lỗi ở một bước thì bỏ phần còn lại của vòng đó,
   để không gửi tiếp request thiếu dữ liệu.
3. Số liệu chỉ tính sau khi ramp xong. Request hết thời gian chờ được tính bằng đúng thời gian
   chờ, để không làm kết quả đẹp hơn thực tế.
4. Hết giờ thì không gửi thêm, đợi request đang chạy tối đa 5 giây. Request bị cắt không tính vào
   kết quả, nhưng có ghi số lượng.

**Giới hạn của cách đo:** server chậm thì người dùng ảo cũng gửi chậm lại. Vì vậy kết quả trả lời
"50 người cùng dùng thì sao", không phải "300 request/giây thì sao".

## Thay đổi trong mã

| Nơi | Thay đổi |
|---|---|
| `core/src/runner.rs` | Tách `run_http` thành chuẩn bị request và gửi bằng một client cho trước. Gửi request thường và quay phim giữ nguyên hành vi |
| `core/src/load.rs` (mới) | Người dùng ảo, ramp, gộp số liệu, ngưỡng, kết quả |
| `core/src/env.rs` | Sửa `{{$uuid}}` và `{{$randomInt}}`: đang tính từ đồng hồ nên trùng nhau khi chạy song song |
| `core/src/http_file.rs` | Đọc và ghi lại `# @load`. Hiện chú thích đầu file bị mất khi lưu trong app |
| `mcp/src/cli.rs`, `mcp/src/main.rs` | Lệnh `load`, công cụ `load_test` |
| `docs/cli.md`, `README.md`, `CHANGELOG.md` | Hướng dẫn |

Để số liệu đúng, khi load test:

- Mỗi người dùng có một client riêng, tạo trước khi đo và giữ kết nối. Hiện mỗi request tạo client mới.
- Đọc file và môi trường một lần lúc bắt đầu. Hiện đọc lại từ ổ đĩa cho mỗi request.
- Đo bằng micro giây; kết quả hiện nay làm tròn đến mili giây.
- Không định dạng lại JSON, và chỉ giữ nội dung phản hồi khi có `@assert` hoặc `@extract`.
- Token OAuth2 lấy một lần trước khi đo. Token hết hạn giữa chừng sẽ hiện thành lỗi 401.
- Gộp thời gian vào histogram (thư viện `hdrhistogram`), nên bộ nhớ không tăng theo số request.

## An toàn

- Chỉ `localhost`, `127.0.0.1` và `::1` chạy được ngay. Host khác phải ghi rõ bằng `--allow-host`.
  Kiểm tra trước khi chạy và trước mỗi request, trên URL đã thay biến. Gặp host lạ thì dừng cả lượt.
- Không theo redirect sang host chưa cho phép.
- Địa chỉ lấy token OAuth2 không cần `--allow-host`, vì chỉ gọi một lần.
- CLI và MCP đều bị chặn khi có `--read-only`.
- Agent chạy được lệnh shell thì cũng tự thêm được `--allow-host`; khi đó lớp chặn là phần duyệt
  lệnh của chính agent.
- *(Đã thay bằng [bước 3](2026-12-30-load-test-scripts-design.md): script được chạy, không còn tuỳ chọn bỏ qua.)* File có `> {% %}` thì báo lỗi và không chạy, trừ khi thêm `--skip-scripts`. Bỏ qua im lặng sẽ
  khiến kết quả "đạt" mà test chưa hề chạy.
- Máy chạy test quá tải thì cảnh báo số liệu không đáng tin: đo độ trễ của một bộ hẹn giờ 10 ms,
  cảnh báo khi p95 trễ quá 20 ms.

## Kiểm tra

Dùng server thử viết trong test, có độ trễ và tỉ lệ lỗi biết trước, nên không cần công cụ ngoài.

1. **Đếm đúng:** không có request bị cắt thì số request trong kết quả bằng số server nhận.
2. **Đo đúng:** server trễ 50 ms, với 1, 50 và 200 người dùng, p50 và p95 lệch tối đa 5 ms so với
   thời gian server tự đo. Chạy riêng trên bản release, không đưa vào CI vì máy CI chậm thất thường.
3. **Lỗi đúng:** server trả 500 cho đúng 1 trong 10 request thì tỉ lệ lỗi là 10%.
4. **Giữ kết nối:** 50 người dùng, chỉ một host, thì server thấy khoảng 50 kết nối.
5. **An toàn:** host chưa cho phép và redirect ra ngoài không nhận được request nào.
6. Mở rồi lưu file trong app vẫn còn `# @load`; dòng lệnh thắng `# @load`; mỗi người dùng nhận
   đúng `{{$user}}`, `{{$loop}}` và biến `# @extract` của riêng mình.
7. MCP: vượt giới hạn hoặc host chưa khai thì không gửi request nào.
8. Test cho ramp, ngưỡng, mã thoát, Ctrl+C, timeout, script `> {% %}`; toàn bộ test cũ vẫn đạt.

**Điều kiện sang bước 2:** mục 1 đến 5 đạt. Mục 2 không đạt thì sửa hoặc dừng, không làm giao diện.
