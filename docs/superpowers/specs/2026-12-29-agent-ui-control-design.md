# Agent điều khiển và xem giao diện BidHero: thiết kế

Trạng thái: đã duyệt (2026-12-29). Nhánh: `feat/agent-ui-control`.

## Mục đích

AI agent bấm được mọi nút của app đang mở qua MCP hoặc CLI, và chụp giao diện để tự đánh giá
đã đúng chưa. Không cần quyền Screen Recording. Bản đầu chỉ hỗ trợ macOS.

## Các hướng đã cân nhắc

| Mã trên nút | Đánh đổi | Kết quả |
|---|---|---|
| Mã chữ ngắn, như `req.send` | Đọc là hiểu, ổn định; phải đặt tên từng nút | **Đã chọn** |
| Morse chấm gạch | Agent dễ đọc nhầm trong ảnh, phải tra bảng | Loại |
| Số tạm mỗi lần chụp | Gọn; số đổi liên tục, không dùng lại được | Loại |

## Các phần

1. **Mã**: thuộc tính `data-code` trên mọi nút, ô nhập và dòng bấm được. Người dùng không thấy.
   Mục trong danh sách có tên kèm theo: `tree.open:users.http#0`. Nếu trùng, mục sau thêm `~2`.
   Test báo lỗi khi có nút thiếu mã hoặc trùng mã trong mã nguồn.
2. **Chụp**: PNG, tuỳ chọn in mã lên nút, kèm danh sách phần tử (mã, chữ, giá trị, vị trí theo
   pixel của ảnh, trạng thái).
3. **Soát lỗi hiển thị**: bị che, bị cắt, nằm ngoài cửa sổ, chữ tràn, thiếu mã.
4. **Điều khiển**: `click`, `menu` (chuột phải), `type`. Đợi app xử lý xong rồi mới trả lời.
   Script quay phim cũng dùng được ba bước này.
5. **Kênh**: dùng chung socket với phần quay phim.

## An toàn

- Công tắc riêng "Allow agent control", mặc định tắt, tách khỏi "Allow recording".
- Agent không làm được: xoá, đóng workspace, thao tác Git làm đổi repo, lưu Settings, đăng nhập
  qua trình duyệt, mở hộp thoại chọn file của hệ thống. Chặn hai lớp: theo mã nút và theo lệnh
  gửi xuống backend.
- Agent chỉ được bỏ thay đổi chưa lưu (`ask.discard`) khi chính nó tạo ra các thay đổi đó.
- Khi đang quay phim, chỉ các lệnh đọc và gửi request (qua mock) được phép, nên script không ghi file.
- Giá trị trong file môi trường private được che trong ảnh, danh sách và câu trả lời.
- Ngoài lúc quay, Send gửi request thật và Save ghi file thật.
