#!/usr/bin/env python3
"""Protocol smoke test for the built plugin executable.

Runs the real release EXE against a tiny fake Nekodrop host over JSON Lines.
It exercises:

* ancsGranted=false: no BLE calls, warning bar + page, in-memory test OTP;
* granted GATT binding write, persistent MAC, ANCS gatt_connect with explicit
  service, DS-before-NS subscribe order, CP request bytes, fragmented DS response;
* OTP extraction, clipboard, notification, bar capsule, dismiss/hidden bar;
* PreExisting and Modified notification filtering;
* tray pause/resume and the test OTP button;
* log privacy, state.json field whitelist, clean exit.

Run after a cloud or local release build:

    python -X utf8 plugins/ancs-otp/scripts/smoke_host.py target/release/nekodrop-ancs-otp.exe
"""

from __future__ import annotations

import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ANCS_SERVICE = "7905f431-b5ce-4e99-a40f-4b1e122d00d0"
NS_UUID = "9fbf120d-6301-42d9-8c58-25e699a21dbd"
CP_UUID = "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9"
DS_UUID = "22eac6e9-24d6-4bb5-be44-b36ace7c7bfb"
BIND_SERVICE = "6e6b6472-616e-6373-6f74-7062696e6401"
BIND_CHAR = "6e6b6472-616e-6373-6f74-7062696e6402"
TEST_DEVICE = "AA:BB:CC:DD:EE:FF"
CONN = 7


def text(notification: dict) -> str:
    return json.dumps(notification, ensure_ascii=False, separators=(",", ":"))


class FakeHost:
    def __init__(self, exe: Path, data_dir: Path, granted: bool) -> None:
        self.exe = exe
        self.data_dir = data_dir
        self.granted = granted
        self.messages: queue.Queue = queue.Queue()
        self.stderr_lines: list[str] = []
        self.stderr_lock = threading.Lock()
        self.calls: list[dict] = []
        self.other: list[dict] = []
        self.clipboard: list[str] = []
        self.notifications: list[dict] = []
        self.closed = False
        self.process = subprocess.Popen(
            [str(exe), "--address", "", "--name", "smoke-host", "--folder", "", "--prefix", "24", "--data", str(data_dir)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self.stdout_thread = threading.Thread(target=self._read_stdout, daemon=True)
        self.stderr_thread = threading.Thread(target=self._read_stderr, daemon=True)
        self.stdout_thread.start()
        self.stderr_thread.start()

    def _read_stdout(self) -> None:
        assert self.process.stdout is not None
        try:
            for line in iter(self.process.stdout.readline, ""):
                line = line.strip()
                if line:
                    self.messages.put(line)
        finally:
            self.messages.put(None)

    def _read_stderr(self) -> None:
        assert self.process.stderr is not None
        for line in iter(self.process.stderr.readline, ""):
            with self.stderr_lock:
                self.stderr_lines.append(line.rstrip("\r\n"))

    def stderr_text(self) -> str:
        with self.stderr_lock:
            return "\n".join(self.stderr_lines)

    def send(self, payload: dict) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write(text(payload) + "\n")
        self.process.stdin.flush()

    def reply(self, call: dict) -> dict:
        name = call.get("call")
        if name in {"clipboard", "notify"}:
            assert self.process.stdin is not None
        reply = {"do": "reply", "seq": call.get("seq", 0), "ok": True}
        if name == "bluetooth_info":
            reply.update(
                on=True,
                address="00:11:22:33:44:55",
                le=True,
                server=True,
                extended=False,
                classic=True,
            )
        elif name == "gatt_serve":
            reply["server"] = 1
        elif name == "gatt_connect":
            reply.update(
                conn=CONN,
                name="iPhone",
                mtu=185,
                services=[
                    {
                        "uuid": ANCS_SERVICE,
                        "characteristics": [
                            {"handle": 41, "uuid": NS_UUID, "properties": ["notify"]},
                            {"handle": 42, "uuid": CP_UUID, "properties": ["write", "write-without-response"]},
                            {"handle": 43, "uuid": DS_UUID, "properties": ["notify"]},
                        ],
                    }
                ],
            )
        elif name == "set_bar":
            assert call.get("visible") in (True, False)
        elif name == "set_menu":
            assert len(call.get("tray", [])) <= 3
        elif name == "set_page":
            assert call["page"]["schema"] == "nekopage/1"
        elif name == "clipboard":
            self.clipboard.append(call["text"])
        elif name == "notify":
            self.notifications.append({"title": call["title"], "text": call["text"]})
        elif name == "ble_scan":
            pass
        elif name in {"gatt_subscribe", "gatt_write", "gatt_close"}:
            pass
        elif name == "gatt_connect":
            pass
        return reply

    def pump_one(self, timeout: float) -> bool:
        try:
            line = self.messages.get(timeout=timeout)
        except queue.Empty:
            return False
        if line is None:
            raise RuntimeError("plugin stdout closed before quit")
        message = json.loads(line)
        if "call" in message:
            self.calls.append(message)
            self.send(self.reply(message))
        else:
            self.other.append(message)
        return True

    def pump_until(self, predicate, description: str, timeout: float = 8.0) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if predicate():
                return
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break
            self.pump_one(min(0.05, remaining))
        if not predicate():
            raise AssertionError(
                f"timed out waiting for {description}\n"
                f"calls: {[c.get('call') for c in self.calls]}\n"
                f"stderr:\n{self.stderr_text()}"
            )

    def pump_for(self, seconds: float) -> None:
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump_one(max(0.0, min(0.05, deadline - time.monotonic())))

    def calls_named(self, name: str) -> list[dict]:
        return [call for call in self.calls if call.get("call") == name]

    def bars(self) -> list[dict]:
        return list(self.calls_named("set_bar"))

    def latest_bar(self) -> dict:
        bars = self.bars()
        assert bars, "no set_bar call has been seen"
        return bars[-1]

    def latest_menu(self) -> dict:
        menus = self.calls_named("set_menu")
        assert menus, "no set_menu call has been seen"
        return menus[-1]

    def latest_page(self) -> dict:
        pages = self.calls_named("set_page")
        assert pages, "no set_page call has been seen"
        return pages[-1].get("page", {})

    def shutdown(self) -> int:
        if not self.closed:
            self.closed = True
            try:
                self.send({"do": "quit"})
                assert self.process.stdin is not None
                self.process.stdin.close()
            except (BrokenPipeError, OSError):
                pass
            returncode = self.process.wait(timeout=6)
        else:
            returncode = self.process.returncode
        self.stdout_thread.join(timeout=2)
        self.stderr_thread.join(timeout=2)
        if self.process.stdout is not None:
            self.process.stdout.close()
        if self.process.stderr is not None:
            self.process.stderr.close()
        return returncode


def values(**overrides) -> dict:
    base = {
        "forwardMode": "otp_only",
        "autoCopy": True,
        "notifyOnOtp": True,
        "maskInNotify": False,
        "displaySeconds": 10,
        "deviceAddress": "",
    }
    base.update(overrides)
    return base


def assert_private_logs(host: FakeHost, granted: bool = False) -> None:
    logs = host.stderr_text()
    for forbidden in ("492013", "招商银行", "请勿泄露", "Your verification", "123456"):
        assert forbidden not in logs, f"private content leaked to stderr: {forbidden!r}\n{logs}"
    if granted:
        assert "ancs: otp matched (len=6)" in logs
        assert "ancs: connected (mtu=185)" in logs


def assert_state(data_dir: Path) -> None:
    state_file = data_dir / "state.json"
    assert state_file.is_file()
    state = json.loads(state_file.read_text(encoding="utf-8"))
    assert set(state) == {"deviceAddress", "deviceAlias"}, state
    assert state["deviceAddress"] == TEST_DEVICE, state
    assert state["deviceAlias"] == "iPhone", state
    serialized = state_file.read_text(encoding="utf-8")
    for forbidden in ("492013", "验证码", "message", "title", "sender"):
        assert forbidden not in serialized
    names = sorted(path.name for path in data_dir.iterdir())
    assert set(names) <= {"state.json", "settings.json"}, names
    assert "state.json" in names, names


def sleep_pumping(host: FakeHost, seconds: float) -> None:
    host.pump_for(seconds)


def run_ungranted(exe: Path, data_dir: Path) -> None:
    host = FakeHost(exe, data_dir, granted=False)
    host.send({"do": "config", "values": values(), "ancsGranted": False})
    host.pump_until(
        lambda: len(host.calls_named("set_bar")) >= 1
        and len(host.calls_named("set_menu")) >= 1
        and len(host.calls_named("set_page")) >= 1,
        "ungranted warning UI",
    )
    bar = host.latest_bar()
    assert bar["tone"] == "warn", bar
    assert "设置 → 插件" in bar["text"], bar
    assert "读取 iPhone 通知（ANCS）" in bar["text"], bar
    page = text(host.latest_page())
    assert "设置 → 插件" in page
    assert "connect-" not in page
    assert not any(c.get("call", "").startswith(("gatt_", "ble_", "bluetooth_")) for c in host.calls)

    host.send({"do": "ui_action", "source": "page", "id": "test_otp"})
    host.pump_until(lambda: host.clipboard and host.notifications, "test otp UI calls")
    assert host.clipboard[-1] == "123456"
    assert "验证码 123456 · 已复制 · NekoDrop 测试" in host.latest_bar()["text"]
    assert host.notifications[-1]["title"] == "iPhone 验证码 · NekoDrop 测试"
    assert host.notifications[-1]["text"] == "123456（已自动复制到剪贴板）"
    assert not any(c.get("call", "").startswith(("gatt_", "ble_", "bluetooth_")) for c in host.calls)
    assert_private_logs(host)
    assert host.shutdown() == 0


def make_ds_custom(uid: int, app_id: str, title: str, subtitle: str, message: str) -> bytes:
    attrs = [
        (0, app_id.encode("utf-8") + b"\x00"),
        (1, title.encode("utf-8") + b"\x00"),
        (2, subtitle.encode("utf-8") + b"\x00"),
        (3, message.encode("utf-8") + b"\x00"),
    ]
    out = bytearray([0]) + uid.to_bytes(4, "little")
    for attr, payload in attrs:
        out.append(attr)
        out.extend(len(payload).to_bytes(2, "little"))
        out.extend(payload)
    return bytes(out)


def make_ds_response(uid: int) -> bytes:
    return make_ds_custom(
        uid,
        "com.apple.MobileSMS",
        "招商银行",
        "",
        "【招商银行】您的验证码是492013，5分钟内有效，请勿泄露。",
    )


def run_granted(exe: Path, data_dir: Path) -> None:
    host = FakeHost(exe, data_dir, granted=True)
    host.send({"do": "config", "values": values(), "ancsGranted": True})
    host.pump_until(
        lambda: host.calls_named("gatt_serve")
        and any(call.get("call") == "ble_scan" and call.get("on") is True for call in host.calls)
        and any(bar.get("visible") is False for bar in host.bars()),
        "granted startup calls",
    )

    serve = host.calls_named("gatt_serve")[0]
    assert serve["service"] == BIND_SERVICE, serve
    assert serve["connectable"] is True and serve["discoverable"] is True, serve
    chars = serve["characteristics"]
    assert len(chars) == 1 and chars[0]["uuid"] == BIND_CHAR, chars
    assert "write" in chars[0]["properties"], chars
    scan = next(c for c in host.calls_named("ble_scan") if c.get("on") is True)
    assert scan.get("active") is True, scan
    assert not host.calls_named("ble_advertise"), "must not use ble_advertise / Apple company id"
    assert host.latest_bar()["visible"] is False

    # Primary binding path: iPhone writes to our custom GATT characteristic.
    host.send(
        {
            "do": "gatt_written",
            "server": 1,
            "uuid": BIND_CHAR,
            "device": TEST_DEVICE,
            "offset": 0,
            "data": "00",
        }
    )
    host.pump_until(lambda: host.calls_named("gatt_connect"), "ANCS gatt_connect after binding write")
    connect = host.calls_named("gatt_connect")[0]
    assert connect["service"] == ANCS_SERVICE, connect
    assert connect["address"] == TEST_DEVICE, connect
    assert connect.get("addressType") == "random", connect
    state = json.loads((data_dir / "state.json").read_text(encoding="utf-8"))
    assert state["deviceAddress"] == TEST_DEVICE, state

    host.pump_until(lambda: len(host.calls_named("gatt_subscribe")) >= 2, "DS and NS subscriptions")
    subs = host.calls_named("gatt_subscribe")
    assert [sub["handle"] for sub in subs[:2]] == [43, 41], subs
    assert all(sub["on"] is True for sub in subs[:2]), subs
    host.pump_until(
        lambda: "ANCS 已连接" in host.latest_page().get("message", ""),
        "connected page state",
    )

    # New notification: Added, not pre-existing, SMS category, UID 0x11223344.
    uid = 0x11223344
    ns_frame = bytes([0, 0x02, 4, 1]) + uid.to_bytes(4, "little")
    host.send({"do": "gatt_value", "conn": CONN, "handle": 41, "data": ns_frame.hex()})
    host.pump_until(lambda: host.calls_named("gatt_write"), "GetNotificationAttributes write")
    write = host.calls_named("gatt_write")[0]
    expected_command = "00" + uid.to_bytes(4, "little").hex() + "00018000028000030002"
    assert write["conn"] == CONN and write["handle"] == 42, write
    assert write["data"] == expected_command, (write["data"], expected_command)

    response = make_ds_response(uid)
    for offset in range(0, len(response), 20):
        host.send(
            {
                "do": "gatt_value",
                "conn": CONN,
                "handle": 43,
                "data": response[offset : offset + 20].hex(),
            }
        )

    host.pump_until(lambda: host.notifications, "OTP clipboard/bar/notification")
    assert host.clipboard and host.clipboard[-1] == "492013", host.clipboard
    otp_bar = host.latest_bar()
    assert otp_bar.get("visible") is True and otp_bar.get("tone") == "ok", otp_bar
    assert otp_bar["text"] == "验证码 492013 · 已复制 · 【招商银行】", otp_bar["text"]
    actions = otp_bar.get("actions", [])
    assert [action["id"] for action in actions] == ["copy_otp", "dismiss_otp"], actions
    assert actions[0]["label"] == "复制验证码" and actions[0]["primary"] is True, actions
    assert actions[1]["label"] == "关闭", actions
    note = host.notifications[-1]
    assert note["title"] == "iPhone 验证码 · 【招商银行】", note
    assert note["text"] == "492013（已自动复制到剪贴板）", note
    menu = host.latest_menu()["tray"]
    assert [item["id"] for item in menu] == ["copy_last", "reconnect", "toggle_pause"], menu
    assert menu[0]["enabled"] is True, menu
    assert menu[2]["checked"] is False, menu
    assert_state(data_dir)

    # Dismiss must clear the active code and hide the idle capsule.
    before_bars = len(host.bars())
    host.send({"do": "ui_action", "source": "bar", "id": "dismiss_otp"})
    host.pump_until(
        lambda: len(host.bars()) > before_bars
        and host.latest_bar().get("visible") is False
        and host.latest_menu()["tray"][0]["enabled"] is False,
        "hidden bar after dismiss",
    )
    assert host.latest_menu()["tray"][0]["enabled"] is False

    # PreExisting and Modified notifications must not issue any query.
    writes_before = len(host.calls_named("gatt_write"))
    clip_before = len(host.clipboard)
    host.send(
        {
            "do": "gatt_value",
            "conn": CONN,
            "handle": 41,
            "data": (bytes([0, 0x04, 4, 1]) + (uid + 1).to_bytes(4, "little")).hex(),
        }
    )
    host.pump_for(0.35)
    host.send(
        {
            "do": "gatt_value",
            "conn": CONN,
            "handle": 41,
            "data": (bytes([1, 0, 4, 1]) + (uid + 2).to_bytes(4, "little")).hex(),
        }
    )
    host.pump_for(0.35)
    assert len(host.calls_named("gatt_write")) == writes_before
    assert len(host.clipboard) == clip_before

    # Pause/resume through the tray menu.
    host.send({"do": "ui_action", "source": "tray", "id": "toggle_pause"})
    host.pump_until(
        lambda: "自动抓取已暂停" in host.latest_bar().get("text", "")
        and host.latest_menu()["tray"][2]["checked"] is True,
        "paused bar and menu",
    )
    assert host.latest_bar()["tone"] == "warn"
    assert host.latest_menu()["tray"][2]["checked"] is True
    host.send({"do": "ui_action", "source": "tray", "id": "toggle_pause"})
    host.pump_until(
        lambda: host.latest_bar().get("visible") is False
        and host.latest_menu()["tray"][2]["checked"] is False,
        "resumed hidden bar and menu",
    )
    assert host.latest_menu()["tray"][2]["checked"] is False

    # Manual test OTP still goes through clipboard and the fixed bar contract.
    before_clip = len(host.clipboard)
    host.send({"do": "ui_action", "source": "page", "id": "test_otp"})
    host.pump_until(
        lambda: len(host.clipboard) > before_clip and host.clipboard[-1] == "123456"
        and "123456" in host.latest_bar().get("text", ""),
        "test OTP clipboard and bar",
    )
    assert host.latest_bar()["text"] == "验证码 123456 · 已复制 · NekoDrop 测试", host.latest_bar()["text"]

    # Let the test-OTP flow finish its page refresh / optional notification.
    # Sending quit while an RPC is waiting would make the harness look hung
    # because this fake host only answers calls while pumping.
    host.pump_for(0.6)
    assert_private_logs(host, granted=True)
    assert_state(data_dir)
    assert host.shutdown() == 0


def run_all_notifications(exe: Path, data_dir: Path) -> None:
    host = FakeHost(exe, data_dir, granted=True)
    host.send(
        {
            "do": "config",
            "values": {},
            "ancsGranted": True,
        }
    )
    host.pump_until(lambda: host.calls_named("gatt_serve"), "gatt_serve in all_notifications mode")
    host.send(
        {
            "do": "gatt_written",
            "server": 1,
            "uuid": BIND_CHAR,
            "device": TEST_DEVICE,
            "offset": 0,
            "data": "01",
        }
    )
    host.pump_until(
        lambda: "ANCS 已连接" in host.latest_page().get("message", ""),
        "connected page in all_notifications mode",
    )
    assert "转发信息模式" in text(host.latest_page())
    assert "仅验证码" in text(host.latest_page())
    assert "全部通知" in text(host.latest_page())
    assert "仅监听系统短信" not in text(host.latest_page())

    # Live-switch forwarding mode via segmented button and save custom 1~60s display duration.
    host.send(
        {
            "do": "ui_action",
            "source": "page",
            "id": "set_mode_all",
        }
    )
    host.pump_until(
        lambda: "已切换为：全部通知" in host.latest_page().get("message", ""),
        "live switch to all_notifications mode",
    )
    host.send(
        {
            "do": "ui_action",
            "source": "page",
            "id": "save_display_seconds",
            "values": {"display_seconds": "25"},
        }
    )
    host.pump_until(
        lambda: "当前显示时长：25 秒" in text(host.latest_page()),
        "custom 1-60s display duration saved",
    )
    saved_settings = json.loads((data_dir / "settings.json").read_text(encoding="utf-8"))
    assert saved_settings["forwardMode"] == "all_notifications", saved_settings
    assert saved_settings["displaySeconds"] == 25, saved_settings

    # 1. Non-OTP WeChat notification must be forwarded as a Windows notification without touching clipboard or OTP bar.
    uid1 = 0x22334455
    host.send(
        {
            "do": "gatt_value",
            "conn": CONN,
            "handle": 41,
            "data": (bytes([0, 0x02, 4, 1]) + uid1.to_bytes(4, "little")).hex(),
        }
    )
    host.pump_until(lambda: len(host.calls_named("gatt_write")) >= 1, "query for general notification")
    resp1 = make_ds_custom(uid1, "com.tencent.xin", "张三", "", "晚上一起吃饭吗？")
    for offset in range(0, len(resp1), 20):
        host.send(
            {
                "do": "gatt_value",
                "conn": CONN,
                "handle": 43,
                "data": resp1[offset : offset + 20].hex(),
            }
        )
    host.pump_until(lambda: len(host.notifications) >= 1, "forwarded general notification")
    assert host.notifications[-1]["title"] == "微信 · 张三", host.notifications[-1]
    assert host.notifications[-1]["text"] == "晚上一起吃饭吗？", host.notifications[-1]
    assert not host.clipboard, host.clipboard
    assert host.latest_bar()["visible"] is False, host.latest_bar()

    # 2. Email OTP in all_notifications mode still extracts & copies even if smsOnly is true.
    uid2 = 0x22334456
    host.send(
        {
            "do": "gatt_value",
            "conn": CONN,
            "handle": 41,
            "data": (bytes([0, 0x02, 6, 1]) + uid2.to_bytes(4, "little")).hex(),
        }
    )
    host.pump_until(lambda: len(host.calls_named("gatt_write")) >= 2, "query for email OTP")
    resp2 = make_ds_custom(uid2, "com.google.Gmail", "Google", "", "Your verification code is 847291.")
    for offset in range(0, len(resp2), 20):
        host.send(
            {
                "do": "gatt_value",
                "conn": CONN,
                "handle": 43,
                "data": resp2[offset : offset + 20].hex(),
            }
        )
    host.pump_until(
        lambda: host.clipboard
        and host.clipboard[-1] == "847291"
        and host.latest_bar().get("visible") is True
        and "847291" in host.latest_bar().get("text", ""),
        "email OTP clipboard and bar in all_notifications mode",
    )
    assert host.latest_bar()["visible"] is True
    assert "847291" in host.latest_bar()["text"]
    host.pump_for(0.4)

    # 3. Verify in-memory history records both items, supports copy, and clears cleanly.
    page_text = text(host.latest_page())
    assert "最近 2 条记录（仅存内存）" in page_text, page_text
    assert "copy_hist_2" in page_text and "copy_hist_1" in page_text, page_text
    assert "验证码 847291" in page_text and "微信 · 张三" in page_text, page_text

    before_clip = len(host.clipboard)
    host.send({"do": "ui_action", "source": "page", "id": "copy_hist_1"})
    host.pump_until(
        lambda: len(host.clipboard) > before_clip
        and host.clipboard[-1] == "晚上一起吃饭吗？",
        "copy general notification from history",
    )

    host.send({"do": "ui_action", "source": "page", "id": "clear_history"})
    host.pump_until(
        lambda: "暂无历史记录" in text(host.latest_page()),
        "history cleared",
    )

    logs = host.stderr_text()
    assert "ancs: notification forwarded" in logs, logs
    assert "ancs: history cleared" in logs, logs
    for forbidden in ("张三", "晚上一起吃饭吗", "847291"):
        assert forbidden not in logs, f"private content leaked: {forbidden!r}"
    assert host.shutdown() == 0


def main() -> int:
    if len(sys.argv) != 2:
        print(f"usage: {Path(sys.argv[0]).name} <nekodrop-ancs-otp.exe>", file=sys.stderr)
        return 2
    exe = Path(sys.argv[1]).resolve()
    if not exe.is_file():
        raise SystemExit(f"executable not found: {exe}")
    with tempfile.TemporaryDirectory(prefix="ancs-otp-smoke-") as tmp:
        base = Path(tmp)
        ungranted = base / "ungranted"
        granted = base / "granted"
        all_notes = base / "all_notes"
        ungranted.mkdir()
        granted.mkdir()
        all_notes.mkdir()
        run_ungranted(exe, ungranted)
        print("smoke: ungranted path OK (no BLE calls, warning UI, test OTP)")
        run_granted(exe, granted)
        print("smoke: granted ANCS flow OK (binding, ANCS query, OTP, bar, menu, privacy)")
        run_all_notifications(exe, all_notes)
        print("smoke: all_notifications mode OK (general forwarding + email OTP + privacy)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
