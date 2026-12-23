"""Capture a native configuration/play bootstrap from a verified release server.

The capture is taken from a real offline-mode vanilla server started from the
prepared, SHA-256-verified release artifacts. The client speaks the pinned
protocol through handshake, login, configuration and the first play frames,
answering only the packets a client must answer to make progress. Every
clientbound frame is recorded byte-for-byte for later codec validation.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import sys
import time

import core

ROOT = core.ROOT


def varint(value: int) -> bytes:
    value &= 0xFFFFFFFF
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            byte |= 0x80
        out.append(byte)
        if not value:
            return bytes(out)


def read_varint_bytes(data: bytes, at: int = 0) -> tuple[int, int]:
    value = 0
    for index in range(5):
        byte = data[at + index]
        value |= (byte & 0x7F) << (7 * index)
        if not byte & 0x80:
            return value, index + 1
    raise ValueError("varint is too long")


def write_string(value: str) -> bytes:
    payload = value.encode("utf-8")
    return varint(len(payload)) + payload


def packet(packet_id: int, data: bytes = b"") -> bytes:
    body = varint(packet_id) + data
    return varint(len(body)) + body


class Connection:
    def __init__(self, host: str, port: int, timeout: float) -> None:
        self.sock = socket.create_connection((host, port), timeout=timeout)
        self.sock.settimeout(timeout)

    def close(self) -> None:
        self.sock.close()

    def send(self, packet_id: int, data: bytes = b"") -> None:
        self.sock.sendall(packet(packet_id, data))

    def _read_exact(self, count: int) -> bytes:
        out = bytearray()
        while len(out) < count:
            chunk = self.sock.recv(count - len(out))
            if not chunk:
                raise EOFError("connection closed")
            out.extend(chunk)
        return bytes(out)

    def _read_varint(self) -> int:
        value = 0
        for index in range(5):
            byte = self._read_exact(1)[0]
            value |= (byte & 0x7F) << (7 * index)
            if not byte & 0x80:
                return value
        raise ValueError("varint is too long")

    def read(self) -> tuple[int, bytes]:
        length = self._read_varint()
        body = self._read_exact(length)
        packet_id, used = read_varint_bytes(body)
        return packet_id, body[used:]


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def write_properties(path: Path, port: int) -> None:
    path.write_text(
        "\n".join(
            [
                "online-mode=false",
                "network-compression-threshold=-1",
                "white-list=false",
                "enforce-whitelist=false",
                "server-ip=127.0.0.1",
                f"server-port={port}",
                "level-name=world",
                "level-type=minecraft\\:normal",
                "level-seed=846692123413862008",
                "generate-structures=false",
                "spawn-protection=0",
                "max-players=2",
                "view-distance=2",
                "simulation-distance=2",
                "difficulty=peaceful",
                "gamemode=survival",
                "enable-status=false",
                "sync-chunk-writes=false",
                "motd=BCore migration probe",
                "",
            ]
        ),
        encoding="utf-8",
    )


def wait_for_ready(server: subprocess.Popen, log: Path, timeout: float) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        if server.poll() is not None:
            raise RuntimeError(
                f"server exited with {server.returncode}: "
                + log.read_text(encoding="utf-8", errors="replace")[-2000:]
            )
        if log.exists():
            text = log.read_text(encoding="utf-8", errors="replace")
            if re.search(r"Done \([^)]*\)! For help", text):
                return
        time.sleep(0.25)
    raise TimeoutError("server did not become ready in time")


def capture_session(
    host: str, port: int, protocol: int, username: str, timeout: float
) -> tuple[list[tuple[int, bytes]], list[tuple[int, bytes]], bytes, dict]:
    connection = Connection(host, port, timeout)
    try:
        handshake = (
            varint(protocol)
            + write_string(host)
            + struct.pack(">H", port)
            + varint(2)
        )
        connection.send(0x00, handshake)
        connection.send(0x00, write_string(username) + bytes(range(16)))
        packet_id, login_payload = connection.read()
        if packet_id != 0x02:
            raise RuntimeError(f"login failed with packet 0x{packet_id:02x}")
        connection.send(0x03)

        configuration: list[tuple[int, bytes]] = []
        while True:
            packet_id, data = connection.read()
            configuration.append((packet_id, data))
            if packet_id == 0x0F:  # select_known_packs
                connection.send(0x07, varint(0))
            elif packet_id == 0x00:  # cookie_request
                connection.send(0x01, data + b"\x00")
            elif packet_id == 0x04:  # keep_alive
                connection.send(0x04, data)
            elif packet_id == 0x05:  # ping
                connection.send(0x05, data)
            elif packet_id == 0x03:  # finish_configuration
                break
            elif packet_id == 0x02:  # disconnect
                raise RuntimeError(f"configuration disconnect: {data!r}")
            if len(configuration) > 2000:
                raise RuntimeError("configuration did not finish")
        connection.send(0x03)

        play: list[tuple[int, bytes]] = []
        started = time.time()
        saw_login = False
        saw_position = False
        saw_chunk = False
        saw_batch_finished = False
        connection.sock.settimeout(1.0)
        while time.time() - started < 12.0 and len(play) < 160:
            try:
                packet_id, data = connection.read()
            except socket.timeout:
                if saw_batch_finished and saw_chunk:
                    break
                if time.time() - started > 6.0:
                    break
                continue
            play.append((packet_id, data))
            if packet_id == 0x32:  # login
                saw_login = True
            elif packet_id == 0x49:  # player_position
                saw_position = True
                _, used = read_varint_bytes(data)
                # 26.3 accept_teleportation carries id + position + rotation
                # (three doubles and two floats), not just the teleport id.
                if len(data) < used + 32:
                    raise RuntimeError(
                        f"short player_position payload: {len(data)} bytes"
                    )
                connection.send(0x00, data[: used + 32])
            elif packet_id == 0x2D:  # keep_alive
                connection.send(0x1C, data)
            elif packet_id == 0x3E:  # ping
                connection.send(0x2D, data)
            elif packet_id == 0x2E:  # level_chunk_with_light
                saw_chunk = True
            elif packet_id == 0x0B:  # chunk_batch_finished
                saw_batch_finished = True
                # Serverbound chunk_batch_received carries desired chunks/tick
                # as a float, not the acknowledged batch size varint.
                connection.send(0x0B, struct.pack(">f", 25.0))
                if saw_chunk:
                    break
        summary = {
            "login_packet": True,
            "configuration_packets": len(configuration),
            "play_packets": len(play),
            "saw_login": saw_login,
            "saw_position": saw_position,
            "saw_chunk": saw_chunk,
            "saw_chunk_batch_finished": saw_batch_finished,
        }
        if not (saw_login and saw_position and saw_chunk and saw_batch_finished):
            raise RuntimeError(f"play capture incomplete: {summary}")
        return configuration, play, login_payload, summary
    finally:
        connection.close()


def write_packets(path: Path, frames: list[tuple[int, bytes]]) -> dict:
    data = bytearray(struct.pack(">I", len(frames)))
    for packet_id, payload in frames:
        data.extend(struct.pack(">i", packet_id))
        data.extend(struct.pack(">I", len(payload)))
        data.extend(payload)
    path.write_bytes(data)
    return {
        "bytes": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "packet_count": len(frames),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preparation", type=Path, required=True)
    parser.add_argument("--version", choices=("26.2", "26.3"), default="26.3")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--timeout", type=float, default=180.0)
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists() or output.parent != ROOT / "target":
        parser.error("output must be an absent direct child of target/")
    if os.environ.get("CARGO_TARGET_DIR") != str(ROOT / "target/build"):
        parser.error("run through scripts/run_generation_check.py")
    release, java = core.environment(args.preparation, args.version)
    identity = release["identity"]
    protocol = identity["protocol_version"]
    output.mkdir()

    run = output / "server"
    run.mkdir()
    port = free_port()
    write_properties(run / "server.properties", port)
    (run / "eula.txt").write_text("eula=true\n", encoding="utf-8")
    classpath = os.pathsep.join(
        map(
            str,
            [
                ROOT / release["jar"]["path"],
                *[ROOT / row["path"] for row in release["libraries"].values()],
            ],
        )
    )
    command = [
        str(java),
        "-Xmx1G",
        "-XX:ActiveProcessorCount=2",
        "-cp",
        classpath,
        "net.minecraft.server.Main",
        "nogui",
    ]
    log = output / "server.log"
    result: dict = {
        "schema": "bcore.native-bootstrap-capture.v1",
        "status": "running",
        "minecraft": args.version,
        "protocol": protocol,
        "data_version": identity["world_version"],
        "jar_sha256": release["jar"]["sha256"],
        "command": command,
    }
    server = None
    try:
        with log.open("xb") as server_log:
            server = subprocess.Popen(
                command,
                cwd=run,
                stdin=subprocess.PIPE,
                stdout=server_log,
                stderr=subprocess.STDOUT,
            )
            wait_for_ready(server, log, args.timeout)
            configuration, play, login_payload, summary = capture_session(
                "127.0.0.1", port, protocol, "BCoreProbe", 20.0
            )
        (output / "login_success.bin").write_bytes(login_payload)
        result["login_success.bin"] = {
            "bytes": len(login_payload),
            "sha256": hashlib.sha256(login_payload).hexdigest(),
            "packet_id": 2,
        }
        result["config_packets.bin"] = write_packets(output / "config_packets.bin", configuration)
        result["play_packets.bin"] = write_packets(output / "play_packets.bin", play)
        result["summary"] = summary
        result["server_log_sha256"] = core.native.digest(log)
        result.update(status="pass")
    except Exception as error:
        result.update(status="fail", error=f"{type(error).__name__}: {error}")
        raise
    finally:
        if server is not None and server.poll() is None:
            try:
                assert server.stdin is not None
                server.stdin.write(b"stop\n")
                server.stdin.flush()
            except OSError:
                pass
            try:
                server.wait(timeout=30)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait(timeout=10)
        core.native.write_json(output / "results.json", result)
        print(json.dumps(result, indent=2), flush=True)


if __name__ == "__main__":
    main()
