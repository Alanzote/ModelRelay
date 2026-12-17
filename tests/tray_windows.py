"""Opt-in interactive Windows acceptance. Run via isolated_controls.py --tray."""
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import shutil
import subprocess
import time
import unittest

from live_cli import package, invoke
from simulation import Client
from supervised_peer import EVENTS


user = c.WinDLL("user32", use_last_error=True)


def api(name, result, *args):
    fn = getattr(user, name)
    fn.restype, fn.argtypes = result, args
    return fn


window = api("FindWindowExW", w.HWND, w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR)
thread_id = api("GetWindowThreadProcessId", w.DWORD, w.HWND, c.POINTER(w.DWORD))
post = api("PostMessageW", w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
send = api("SendMessageTimeoutW", w.LPARAM, w.HWND, w.UINT, w.WPARAM, w.LPARAM,
           w.UINT, w.UINT, c.POINTER(c.c_size_t))
get_item = api("GetMenuStringW", c.c_int, w.HMENU, w.UINT, w.LPWSTR, c.c_int, w.UINT)
item_count = api("GetMenuItemCount", c.c_int, w.HMENU)
get_state = api("GetMenuState", w.UINT, w.HMENU, w.UINT, w.UINT)
register = api("RegisterWindowMessageW", w.UINT, w.LPCWSTR)
exists = api("IsWindow", w.BOOL, w.HWND)


def pid(hwnd):
    value = w.DWORD()
    thread_id(hwnd, c.byref(value))
    return value.value


def find(name, owner=None):
    hwnd = None
    while True:
        hwnd = window(None, hwnd, name, None)
        if not hwnd or owner is None or pid(hwnd) == owner:
            return hwnd


def wait(probe, seconds=6):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        result = probe()
        if result:
            return result
        time.sleep(.04)
    raise AssertionError("Timed out waiting for " + probe.__name__)


def query(hwnd, message, timeout=600):
    result = c.c_size_t()
    if not send(hwnd, message, 0, 0, 2, timeout, c.byref(result)):
        raise AssertionError("Tray window did not respond")
    return result.value


def labels(menu):
    # MN_GETHMENU returns a native popup menu. Read by position, including
    # disabled status rows. Never click the desktop or send global input.
    entries = []
    for index in range(item_count(menu)):
        text = c.create_unicode_buffer(512)
        get_item(menu, index, text, len(text), 0x400)
        state = get_state(menu, index, 0x400)
        entries.append((text.value.replace("&", "").lower(), not state & 0x803))
    return entries

CLASS = "ModelRelay.Tray.Window"
get_child = api("GetDlgItem", w.HWND, w.HWND, c.c_int)
get_text = api("GetWindowTextW", c.c_int, w.HWND, w.LPWSTR, c.c_int)
kernel = c.WinDLL("kernel32", use_last_error=True)
kernel.OpenProcess.restype = w.HANDLE
kernel.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
kernel.CloseHandle.argtypes = [w.HANDLE]


def image(hwnd):
    handle = kernel.OpenProcess(0x1000, False, pid(hwnd))
    if not handle:
        raise c.WinError(c.get_last_error())
    try:
        length = w.DWORD(32768)
        text = c.create_unicode_buffer(length.value)
        if not kernel.QueryFullProcessImageNameW(handle, 0, text, c.byref(length)):
            raise c.WinError(c.get_last_error())
        return Path(text.value)
    finally:
        kernel.CloseHandle(handle)


class Tray(unittest.TestCase):
    def open_tray(self, gui=False):
        self.assertFalse(find(CLASS))
        if gui:
            launcher = self.cli.with_name("modelrelay-tray.exe")
            shutil.copyfile("target/debug/modelrelay-tray.exe", launcher)
            subprocess.run([launcher], check=True, timeout=12)
        else:
            invoke(self.cli, "tray", "--port", "0", success=True)
        h = wait(lambda: find(CLASS))
        self.assertEqual(image(h), self.cli)
        self.h = h
        self.owner = pid(h)

    def click(self, key=None, state=None):
        # Simulate a v4 keyboard notification at a fixed menu origin. Send
        # mnemonics only to the private window and verify enabled items first.
        for _ in range(12):
            self.assertEqual(pid(self.h), self.owner)
            self.assertTrue(post(self.h, 0x8001, 180 | (180 << 16), (1 << 16) | 0x401))
            popup = wait(lambda: find("#32768", self.owner), 2)
            items = labels(query(popup, 0x1e1))
            eligible = (state is None or any(label.startswith("details") and label.endswith(state)
                                             for label, _ in items))
            enabled = {label.split("…")[0].split(" ")[0] for label, on in items if on and label}
            if key:
                eligible &= key in enabled
            if key and eligible:
                ch = {"start":"s", "stop":"t", "restart":"e", "quit":"q",
                      "refresh":"r", "details":"d"}[key]
                self.assertTrue(post(self.h, 0x102, ord(ch), 1))
            else:
                post(self.h, 0x1f, 0, 0)
            wait(lambda: not exists(popup), 2)
            if eligible:
                return items
            time.sleep(.25)
        self.fail(("menu state", state, key, items))

    def answer(self, button, required):
        dialog = wait(lambda: find("#32770", self.owner))
        # Windows may give the sole OK button IDCANCEL for Escape handling.
        def target():
            return get_child(dialog, button) or (button == 1 and get_child(dialog, 2))
        wait(target)
        parts = []
        part = None
        while True:
            part = window(dialog, part, "Static", None)
            if not part:
                break
            text = c.create_unicode_buffer(8192)
            get_text(part, text, len(text))
            parts.append(text.value)
        body = " ".join(parts).lower()
        for phrase in required:
            self.assertIn(phrase, body)
        if button in (6, 7):
            self.assertEqual(query(dialog, 0x400) & 0xffff, 7)  # DM_GETDEFID
        query(self.h, 0)  # The tray still pumps messages during consent.
        self.assertTrue(post(target(), 0xf5, 0, 0))  # BM_CLICK
        wait(lambda: not exists(dialog))

    def status(self):
        return json.loads(invoke(self.cli, "status", "--json", success=True))

    def test_notification_area(self):
        if b'ModelRelay-test-' not in Path('src/control.rs').read_bytes():
            self.fail("Use tests/isolated_controls.py --tray to isolate discovery")
        with package() as (peer, cli, _):
            self.cli = cli
            self.h = None
            self.owner = None
            start = ["idle", "exclusive", "sha-256", "fast", "deep", "unload"]
            try:
                self.open_tray()
                invoke(cli, "tray", "--port", "0")
                self.assertEqual(pid(find(CLASS)), self.owner)
                post(self.h, register("TaskbarCreated"), 0, 0)
                post(self.h, 0x111, 3, 0)  # Untrusted WM_COMMAND must not start.
                self.click("start", "stopped")
                self.answer(7, start)
                self.click("refresh", "stopped")
                self.assertEqual(peer.sessions, 0)
                self.click("start", "stopped")
                self.answer(6, start)
                self.click("details", "running")
                row = self.status()
                self.answer(1, [row["run_id"], row["listener"], row["backend"], "external"])
                self.assertEqual(peer.calls.count("loadModel"), 0)
                self.click("stop", "running")
                self.answer(7, [row["run_id"], "drain"])
                self.assertEqual(self.status()["run_id"], row["run_id"])
                self.click("restart", "running")
                self.answer(6, [row["run_id"], "drain"])
                self.answer(6, start)
                self.click("quit", "running")
                wait(lambda: not exists(self.h))
                second = self.status()
                self.assertNotEqual(row["run_id"], second["run_id"])
                self.assertEqual(row["listener"], second["listener"])
                self.open_tray(gui=True)
                client = Client(second["listener"], cli.parent)
                peer.fault = "hold"
                with client.send("fast", stream=True).getresponse() as response:
                    prefix = response.read(17)
                    self.click("stop", "busy")
                    self.answer(6, [second["run_id"], "drain"])
                    # Drain closes HTTP admission immediately. The authenticated
                    # control pipe continues serving the held stream's status.
                    wait(lambda: self.status()["draining"], 2)
                    query(self.h, 0)
                    self.assertNotIn("unloadModel", peer.calls)
                    peer.release.set()
                    self.assertEqual(prefix + response.read(), EVENTS)
                self.click("quit", "stopped")
                wait(lambda: not exists(self.h))
                self.assertEqual(peer.calls.count("unloadModel"), 1)
                self.assertIsNone(peer.info)
            finally:
                peer.release.set()
                if self.h and pid(self.h) == self.owner:
                    post(self.h, 0x1f, 0, 0)
                    def closed():
                        if pid(self.h) != self.owner:
                            return True
                        dlg = find("#32770", self.owner)
                        if dlg:
                            post(dlg, 0x10, 0, 0)
                        post(self.h, 0x10, 0, 0)
                        return False
                    wait(closed, 12)
                # Only the isolated test binary can authenticate this run.
                listing = subprocess.run([cli, "status", "--json"], capture_output=True, timeout=6)
                if listing.returncode == 0 and listing.stdout.strip().startswith(b"{"):
                    run = json.loads(listing.stdout)
                    invoke(cli, "stop", "--run", run["run_id"], success=True)


if __name__ == "__main__":
    unittest.main()
