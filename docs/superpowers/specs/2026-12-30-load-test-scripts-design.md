# Chạy script `> {% %}` khi load test: thiết kế

Trạng thái: đã duyệt (2026-12-30). Bước 3 của [load test](2026-12-30-load-test-design.md).

## Mục đích

File `.http` có script đang chạy được bằng Collection Runner thì load test được ngay, không phải
đổi script thành `# @extract` và `# @assert`. Hiện load test từ chối những file này, hoặc phải
đồng ý bỏ qua script.

**Không làm:** script chạy trước khi gửi request, đọc file hay gọi mạng từ script, thêm hàm mới cho
`client` và `response`, hiện nội dung `client.log`.

## Số đo

Đo bản release trên máy này (12 nhân), script có 2 `client.test` và 1 `client.global.set`.

Chi phí mỗi lần chạy, trung vị:

| Phản hồi | Tạo máy JavaScript mới (như hiện nay) | Dùng lại một máy |
|---|---|---|
| 80 byte | 0,5 ms | 0,02 ms |
| 6 KB | 1,1 ms | 0,5 ms |
| 59 KB | 6,7 ms | 5,1 ms |

Ảnh hưởng tới số đo, server thử trễ 50 ms, 200 người dùng:

| Cách chạy script | p95, script nhẹ | p95, script đọc JSON 6 KB | Request/giây, JSON 6 KB |
|---|---|---|---|
| Không chạy script | 56 ms | 59 ms | 3.750 |
| Ngay trên luồng gửi request | 55 ms | **144 ms** (sai) | 2.827 |
| Trên luồng riêng, tối đa nửa số nhân | 52 ms | 53 ms | 3.086 |

Vậy script phải chạy trên luồng riêng, nếu không kết quả sẽ đổ lỗi cho server. Mỗi cách mới đo
một lượt 4 giây.

## Các hướng đã cân nhắc

| Hướng | Đánh đổi | Kết quả |
|---|---|---|
| Máy JavaScript mới cho mỗi phản hồi, chạy trên luồng riêng có giới hạn | Dùng nguyên mã hiện có, script cho cùng kết quả với Collection Runner; script nặng làm giảm số request/giây | **Chọn** |
| Dùng lại máy JavaScript | Script nhẹ nhanh hơn khoảng 20 lần, JSON lớn chỉ 1,3 đến 2 lần; biến toàn cục của script có thể lẫn giữa các người dùng | Loại |
| Đổi sang QuickJS hoặc V8 | Có thể nhanh hơn (chưa đo); thêm thư viện C/C++ và hành vi có thể khác lúc gửi request thường | Loại |

## Hành vi

1. Script chạy sau khi có phản hồi, sau `# @assert` và `# @extract`, như Collection Runner. Status
   từ 400 hoặc `# @assert` sai thì request đã là lỗi, nên không chạy script nữa.
2. `client.test` sai thì request là lỗi, loại `test failed: <tên>`. Script hỏng thì loại
   `script error: <lý do>`. Người dùng đó bỏ phần còn lại của vòng, như mọi lỗi khác.
3. Giá trị từ `client.global.set` dùng được bằng `{{ }}` ở các request sau. Nó là của riêng từng
   người dùng và bắt đầu lại ở mỗi vòng, giống `# @extract`.
4. `client.log` bị bỏ qua.
5. **Thời gian script không tính vào thời gian phản hồi.** Nhưng người dùng ảo phải đợi script
   xong mới gửi request tiếp, nên số request/giây có thể giảm. Khi thời gian chờ script vượt 10%
   tổng thời gian của các người dùng, kết quả có cảnh báo nói rõ điều đó.
6. Tên biến do script đặt không biết trước được. Vì vậy `{{ }}` thiếu giá trị ở request đứng sau
   một request có script không còn bị báo trước khi chạy, mà thành lỗi `{{token}} has no value`
   lúc chạy. File không có script vẫn được kiểm tra trước như cũ.
7. Host lấy từ giá trị của script vẫn bị kiểm tra trước mỗi request như hiện nay.

**Bỏ hẳn phần bỏ qua script:** `--skip-scripts`, `skip_scripts` của công cụ MCP và ô tích trong
app. Chúng chỉ có vì script chưa chạy được, và chưa phát hành bản nào. File có script sẽ chạy
script, không cần chọn gì.

## An toàn

- Script không đọc được file, không gọi được mạng; chỉ thấy phản hồi và các biến đã lấy được.
- Vòng lặp vô hạn và đệ quy vô hạn đã có giới hạn sẵn (đo được: dừng sau 18 ms và 1 ms).
- Biểu thức chính quy tệ có thể treo lâu và không ngắt được (đo được một ca 30 giây). Script nào
  chạy quá 5 giây thì dừng cả lượt và báo tên request. Luồng đang kẹt vẫn tốn CPU cho tới khi
  script tự xong; với CLI thì hết khi lệnh thoát.
- Nút Stop, Ctrl+C và lúc hết giờ không đợi script quá 5 giây.

## Thay đổi trong mã

| Nơi | Thay đổi |
|---|---|
| `core/src/load.rs` | Chạy script trên luồng riêng, tối đa nửa số nhân cùng lúc; loại lỗi mới, cảnh báo, giới hạn 5 giây; bỏ `skip_scripts` |
| `core/src/script.rs` | Không đổi |
| `mcp/src/load_cli.rs`, `cli.rs`, `main.rs` | Bỏ tuỳ chọn bỏ qua script; lệnh thoát ngay cả khi còn script kẹt |
| `src-tauri/src/load_test.rs`, `LoadTest.ts`, `BhModals.ts`, `main.ts` | Bỏ ô tích |
| `docs/load-test.md`, `docs/cli.md`, `CHANGELOG.md` | Cập nhật |

## Kiểm tra

1. Cùng một file có script, load test và Collection Runner cho cùng kết quả đạt hay lỗi.
2. Mỗi người dùng nhận đúng giá trị `client.global.set` của mình, và bắt đầu lại ở mỗi vòng.
3. `client.test` sai và script hỏng được đếm đúng số lượng, đúng loại.
4. Script chậm không làm tăng thời gian phản hồi, và có cảnh báo.
5. Script treo thì lượt dừng trong khoảng 5 giây; CLI thoát được.
6. **Độ chính xác, bản release:** 50 và 200 người dùng, script đọc JSON 6 KB, p50 và p95 lệch tối
   đa 5 ms so với server tự đo. Không đạt thì dừng lại báo, không phát hành.
7. File không có script: toàn bộ test cũ vẫn đạt.
8. Chạy lại màn hình load test trên app thật với file có script.
