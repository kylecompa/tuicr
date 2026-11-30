#!/usr/bin/env python3
# With `image_protocol = "halfblocks"`, the PR overview draws images inline. tuicr asks GitHub for the rendered
# description (GraphQL bodyHTML, whose private image URLs are signed and expire) only when the overview opens, then
# downloads each image from that signed URL. Opening the PR alone fetches nothing.
import http.server
import struct
import threading
import zlib

from e2e import Scenario, repos, scenario


def png(width: int, height: int) -> bytes:
    """Red and blue stripes 10 px tall, so every half-block cell has two colours and draws as `▀` (one colour would
    draw as coloured spaces)."""
    rows = [b"\xff\x00\x00" * width if (y // 10) % 2 == 0 else b"\x00\x00\xff" * width for y in range(height)]
    raw = b"".join(b"\x00" + row for row in rows)

    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


@scenario
def main(s: Scenario) -> None:
    served: list[str] = []
    image = png(80, 80)

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            served.append(self.path)
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(image)))
            self.end_headers()
            self.wfile.write(image)

        def log_message(self, format: str, *args: object) -> None:
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    s.env["E2E_IMAGE_BASE"] = f"http://127.0.0.1:{server.server_address[1]}"
    repos.write(s.dir / "config" / "tuicr" / "config.toml", 'image_protocol = "halfblocks"\n')

    tui = s.pr_open("markdown_body", keep=True)  # keep=True: start would wipe the config written above
    tui.expect(r"\[image: login screen\]")
    tui.forge_reject("bodyHTML")
    assert not served, f"images fetched before the overview opened: {served}"

    tui.keys(";o").wait_for("PR #1 Overview")
    tui.wait_forge_log("bodyHTML")
    tui.wait_for("▀")  # the halfblock image
    assert served == ["/shot.png?jwt=signed"], served
    tui.keys("q").wait_gone("PR #1 Overview")
    server.shutdown()
    tui.quit()
