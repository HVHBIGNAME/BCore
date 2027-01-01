"""Exercise the embedded dashboard against isolated BCore servers and two TCP players."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import struct
import subprocess
import time
from contextlib import ExitStack, closing, contextmanager
from pathlib import Path

from capture_bootstrap import ROOT, Connection, read_varint_bytes, varint, write_string
from playwright.sync_api import expect, sync_playwright

HOST = "127.0.0.1"
PLAYERS = ["Artemis", "Quartz"]
WIDTHS = (320, 375, 390, 600, 768, 880, 960, 1366)


def sha(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def command(process, line):
    process.stdin.write(line + "\n")
    process.stdin.flush()


@contextmanager
def server(binary: Path, root: Path, version: str, control_port=0):
    root.mkdir()
    log = root / "server.log"
    args = [
        binary,
        "--host",
        HOST,
        "--port",
        "0",
        "--control-port",
        str(control_port),
        "--world",
        root / "world",
        "--view-distance",
        "1",
        "--seed",
        "846692123413862008",
    ]
    if version == "26.2":
        args.extend(["--protocol", version])
    with (
        log.open("xb") as output,
        subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=output,
            stderr=subprocess.STDOUT,
            text=True,
            cwd=root,
        ) as process,
    ):
        try:
            deadline = time.monotonic() + 30
            while process.poll() is None and time.monotonic() < deadline:
                text = log.read_text(encoding="utf-8")
                game = re.search(r"listening on 127\.0\.0\.1:(\d+)", text)
                http = re.search(r"dashboard: http://127\.0\.0\.1:(\d+)/", text)
                if game and http:
                    yield process, int(game[1]), int(http[1])
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError(f"BCore did not announce both listeners; see {log}")
        finally:
            if process.poll() is None:
                command(process, "stop")
            try:
                process.wait(timeout=45)
            except subprocess.TimeoutExpired:
                process.kill()
                raise
            if process.returncode:
                raise RuntimeError(f"BCore exit {process.returncode}: {log}")


def join(connection, port, protocol, name):
    connection.send(
        0, varint(protocol) + write_string(HOST) + struct.pack(">H", port) + varint(2)
    )
    connection.send(0, write_string(name) + bytes([PLAYERS.index(name) + 1]) * 16)
    if connection.read()[0] != 2:
        raise RuntimeError(f"{name} failed to log in")
    connection.send(3)
    packs = 15 if protocol == 777 else 14
    for _ in range(512):
        packet, _ = connection.read()
        if packet == packs:
            connection.send(7, varint(0))
        elif packet == 3:
            connection.send(3)
            break
    else:
        raise RuntimeError("No configuration acknowledgement")
    receive_view(connection, protocol)


def receive_view(connection, protocol):
    offset = int(protocol == 777)
    chunks = set()
    deadline = time.monotonic() + 150
    while time.monotonic() < deadline:
        packet, data = connection.read()
        if packet == 72 + offset:
            _, n = read_varint_bytes(data)
            # 777 also confirms position and rotation, skipping the velocity vector.
            confirm = data[n : n + 24] + data[n + 48 : n + 56] if offset else b""
            connection.send(0, data[:n] + confirm)
        elif packet == 44 + offset:
            connection.send(28, data)
        elif packet == 45 + offset:
            chunks.add(struct.unpack_from(">ii", data))
        elif packet == 11:
            connection.send(11, struct.pack(">f", 4.0))
            if len(chunks) == 9:
                connection.send(44)
                return
    raise TimeoutError(f"Received only {len(chunks)} of 9 chunks")


def refresh(page):
    with page.expect_response("**/runtime") as reply:
        page.locator("#refresh").click()
    expect(page.locator("#refresh")).to_be_enabled()
    return reply.value.json()


def check_layout(page, width):
    overflow = page.evaluate("document.documentElement.scrollWidth - window.innerWidth")
    assert overflow <= 0, (width, overflow)
    for selector in ("#auto", "#refresh", "#tps", "#peak", "#clock", "#count"):
        expect(page.locator(selector)).to_be_visible()


def check_players(page, url):
    data = refresh(page)
    assert data["players"] == PLAYERS
    assert data["chunks"]["cached"] >= 9 and data["view_distance"] == 1
    assert data["ticks"]["total_ticks"] > 0 and data["status"] == "running"
    assert data["difficulty"] == 3 and 13000 <= data["day_time"] < 23000
    assert page.request.get(url + "players").json() == {"players": PLAYERS}
    assert page.request.get(url + "metrics").json() == {
        "players": 2,
        "view_distance": 1,
        "shutting_down": False,
    }
    expect(page.locator("#roster li")).to_have_text(PLAYERS)
    expect(page.locator("#count")).to_have_text("2 / 20")
    expect(page.locator("#sky")).to_have_class("landscape night")
    expect(page.locator("#difficulty")).to_have_text("Сложная")
    return data


def check_mobile(browser, url, root, errors):
    page = browser.new_page(
        viewport={"width": 390, "height": 844},
        is_mobile=True,
        has_touch=True,
        locale="ru-RU",
    )
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(url + "admin.html")
    expect(page.locator("#roster li")).to_have_text(PLAYERS)
    check_layout(page, 390)
    page.locator('[data-minutes="5"]').tap()
    expect(page.locator("#start")).to_have_text("−5 мин")
    expect(page.locator("#sky")).to_have_class("landscape night")
    page.screenshot(path=root / "mobile.png", full_page=True)
    page.close()


def check_recovery(page, root):
    before = page.locator("#total").inner_text()
    page.context.set_offline(True)
    page.locator("#refresh").click()
    expect(page.locator("#status")).to_have_text("Нет связи")
    expect(page.locator("#notice")).to_contain_text("последние")
    expect(page.locator("#total")).to_have_text(before)
    page.screenshot(path=root / "offline.png", full_page=True)
    page.context.set_offline(False)
    page.locator("#auto").click()
    expect(page.locator("#status")).to_have_text("В сети")
    expect(page.locator("#notice")).to_be_hidden()
    expect(page.locator("#total")).not_to_have_text(before, timeout=12000)


def check_windows(data, log):
    reports = re.findall(
        r"TPS: ([\d.]+) \((\d+) ticks\), max gameplay work ([\d.]+) ms", log
    )
    history = data["ticks"]["history"]
    assert 1 <= len(history) <= min(60, len(reports))
    for row, expected in zip(history, reports):
        assert (
            row["elapsed_ms"] >= 5000
            and row["avg_gameplay_ms"] <= row["max_gameplay_ms"]
        )
        assert math.isclose(row["tps"], row["ticks"] * 1000 / row["elapsed_ms"])
        assert (
            f"{row['tps']:.1f}",
            str(row["ticks"]),
            f"{row['max_gameplay_ms']:.2f}",
        ) == expected
    return len(history)


def check_values(page, data):
    row = data["ticks"]["history"][-1]
    expect(page.locator("#tps")).to_have_text(f"{row['tps']:.1f}".replace(".", ","))
    for key, field in [("#average", "avg_gameplay_ms"), ("#peak", "max_gameplay_ms")]:
        value = row[field]
        text = "< 0,01" if 0 < value < 0.005 else f"{value:.2f}".replace(".", ",")
        expect(page.locator(key)).to_have_text(f"{text} мс")
    assert int(page.locator("#cached").inner_text()) == data["chunks"]["cached"]
    assert int(page.locator("#pending").inner_text()) == data["chunks"]["pending"]


def run(browser, binary, root, version, protocol, data_version):
    root.mkdir()
    page = browser.new_page(viewport={"width": 1366, "height": 900}, locale="ru-RU")
    errors, requests = [], []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("request", lambda req: requests.append((req.method, req.url)))
    with server(binary, root / "live", version) as (process, port, http):
        url = f"http://{HOST}:{http}/"
        page.goto(url)
        expect(page.locator("#count")).to_have_text("0 / 20")
        assert page.request.get(url + "health").json() == {
            "status": "ok",
            "minecraft": version,
            "protocol": protocol,
        }
        with ExitStack() as clients:
            for name in reversed(PLAYERS):
                connection = clients.enter_context(closing(Connection(HOST, port, 150)))
                join(connection, port, protocol, name)
            page.locator("#line[d]").wait_for(state="attached", timeout=16000)
            expect(page.locator("#roster li")).to_have_text(PLAYERS, timeout=12000)
            page.locator("#auto").click()
            expect(page.locator("#status")).to_have_text("На паузе")
            command(process, "difficulty hard\ntime set midnight")
            paused = len(requests)
            check_mobile(browser, url, root, errors)
            assert len(requests) == paused
            data = check_players(page, url)
            assert data["protocol"] == protocol and data["data_version"] == data_version
            for width in WIDTHS:
                page.set_viewport_size({"width": width, "height": 900})
                check_layout(page, width)
            check_recovery(page, root)
            command(process, "time set day")
            data = refresh(page)
            expect(page.locator("#sky")).to_have_class("landscape")
            check_values(page, data)
            page.screenshot(path=root / "desktop.png", full_page=True)
        expect(page.locator("#count")).to_have_text("0 / 20", timeout=12000)
        assert page.request.get(url + "players").json() == {"players": []}
    page.locator("#refresh").click()
    expect(page.locator("#status")).to_have_text("Нет связи")
    with server(binary, root / "restart", version, http):
        fresh = refresh(page)
        assert not fresh["ticks"]["history"] and fresh["chunks"] == {
            "cached": 0,
            "pending": 0,
        }
        expect(page.locator("#waiting")).to_be_visible()
        expect(page.locator("#line[d]")).to_have_count(0)
        page.locator("#line[d]").wait_for(state="attached", timeout=16000)
        expect(page.locator("#status")).to_have_text("В сети")
    page.close()
    assert not errors, errors
    assert all(
        method == "GET" and address.startswith(url) for method, address in requests
    )
    log = root / "live/server.log"
    return {
        "protocol": protocol,
        "players": data["players"],
        "chunks": data["chunks"],
        "displayed_report": data["ticks"]["history"][-1],
        "matching_windows": check_windows(data, log.read_text(encoding="utf-8")),
        "widths": WIDTHS,
        "mobile": [390, 844],
        "page_errors": errors,
        "same_origin_gets": len(requests),
        "server_log_sha256": sha(log),
        "restart_log_sha256": sha(root / "restart/server.log"),
        "screenshots": {f.name: sha(f) for f in sorted(root.glob("*.png"))},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--chromium")
    args = parser.parse_args()
    binary, output = args.binary.resolve(strict=True), args.output.resolve()
    if output.parent != ROOT / "target" or output.exists():
        parser.error("use a new directory directly under target/")
    output.mkdir()
    results = {"binary_sha256": sha(binary), "driver_sha256": sha(Path(__file__))}
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium)
        results["chromium"] = browser.version
        for version, protocol, data in [("26.3", 777, 5023), ("26.2", 776, 4903)]:
            results[version] = run(
                browser, binary, output / version, version, protocol, data
            )
            print(
                version,
                "OK",
                results[version]["matching_windows"],
                "matched windows",
                flush=True,
            )
        browser.close()
    assert sha(binary) == results["binary_sha256"]
    (output / "results.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
