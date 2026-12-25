"""Opt-in interactive Windows acceptance for standalone modelrelay-tray.exe.
Run via tests/desktop/isolated_controls.py --tray.
"""
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time
import unittest

for _sub in ("fixtures", "offline"):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / _sub))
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
register = api("RegisterWindowMessageW", w.UINT, w.LPCWSTR)
exists = api("IsWindow", w.BOOL, w.HWND)
visible = api("IsWindowVisible", w.BOOL, w.HWND)

CLASS = "ModelRelay.Tray.Window"
POPOVER_TITLE = "ModelRelay Popover"
MAIN_TITLE = "ModelRelay"
WM_TRAY_ICON = 0x8001
NIN_SELECT = 0x0400
WM_LBUTTONUP = 0x0202
WM_LBUTTONDBLCLK = 0x0203
WM_RBUTTONUP = 0x0205
WM_CONTEXTMENU = 0x007B

kernel = c.WinDLL("kernel32", use_last_error=True)
kernel.OpenProcess.restype = w.HANDLE
kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
kernel.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.WaitForSingleObject.restype = w.DWORD
kernel.CloseHandle.argtypes = [w.HANDLE]


def wait_exit(process_id, timeout_ms=6000):
    handle = kernel.OpenProcess(0x00100000, False, process_id)
    if not handle:
        return
    try:
        if kernel.WaitForSingleObject(handle, timeout_ms) != 0:
            raise AssertionError(f"Tray process {process_id} did not exit")
    finally:
        kernel.CloseHandle(handle)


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


def find_by_title(title, owner=None, require_visible=False):
    hwnd = None
    while True:
        hwnd = window(None, hwnd, None, title)
        if not hwnd:
            return None
        if owner is not None and pid(hwnd) != owner:
            continue
        if require_visible and not visible(hwnd):
            continue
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
        self.tray_exe = self.cli.with_name("modelrelay-tray.exe")
        if not self.tray_exe.exists():
            shutil.copyfile("target/debug/modelrelay-tray.exe", self.tray_exe)
        if gui:
            self.tray_proc = subprocess.Popen([self.tray_exe, "--port", "0"])
        else:
            invoke(self.cli, "tray", "--port", "0", success=True)
        h = wait(lambda: find(CLASS))
        self.assertEqual(image(h), self.tray_exe)
        self.h = h
        self.owner = pid(h)

    def post_tray(self, code):
        wparam = 1500 | (1020 << 16)
        lparam = (1 << 16) | code
        self.assertTrue(post(self.h, WM_TRAY_ICON, wparam, lparam))

    def status(self):
        return json.loads(invoke(self.cli, "status", "--json", success=True))

    def test_notification_area(self):
        if b'ModelRelay-test-' not in Path('crates/modelrelay-core/src/control.rs').read_bytes():
            self.fail("Use tests/desktop/isolated_controls.py --tray to isolate discovery")
        with package() as (peer, cli, _):
            self.cli = cli
            self.h = None
            self.owner = None
            self.tray_proc = None
            try:
                # 1. Tray-first startup: zero visible UI windows, single-instance lock focuses main window.
                self.open_tray(gui=False)
                self.assertIsNone(find_by_title(POPOVER_TITLE, self.owner, require_visible=True))
                self.assertIsNone(find_by_title(MAIN_TITLE, self.owner, require_visible=True))
                invoke(cli, "tray", "--port", "0", success=True)
                self.assertEqual(pid(find(CLASS)), self.owner)
                focused_w = wait(lambda: find_by_title(MAIN_TITLE, self.owner, require_visible=True))
                post(focused_w, 0x10, 0, 0)  # Hide main window back to tray
                wait(lambda: not exists(focused_w))
                post(self.h, register("TaskbarCreated"), 0, 0)
                query(self.h, 0)
                self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))

                # 2. v4 LeftClick opens borderless popover and keeps it open past grace window.
                self.post_tray(WM_LBUTTONUP)
                self.post_tray(NIN_SELECT)
                pop = wait(lambda: find_by_title(POPOVER_TITLE, self.owner, require_visible=True))
                time.sleep(0.65)
                self.assertTrue(exists(pop) and visible(pop), "popover closed prematurely")

                # 3. Second LeftClick closes popover cleanly without bouncing back open.
                self.post_tray(WM_LBUTTONUP)
                self.post_tray(NIN_SELECT)
                wait(lambda: not exists(pop))
                time.sleep(0.35)
                self.assertIsNone(find_by_title(POPOVER_TITLE, self.owner, require_visible=True))

                # 4. RightClick opens popover; DoubleClick switches to main window without stray popover.
                self.post_tray(WM_RBUTTONUP)
                self.post_tray(WM_CONTEXTMENU)
                wait(lambda: find_by_title(POPOVER_TITLE, self.owner, require_visible=True))
                self.post_tray(WM_LBUTTONDBLCLK)
                self.post_tray(WM_LBUTTONUP)
                self.post_tray(NIN_SELECT)
                main_w = wait(lambda: find_by_title(MAIN_TITLE, self.owner, require_visible=True))
                time.sleep(0.2)
                self.assertIsNone(find_by_title(POPOVER_TITLE, self.owner, require_visible=True))
                post(main_w, 0x10, 0, 0)  # Hide main window back to tray
                wait(lambda: not exists(main_w))

                # 5. Live sibling relay coexistence + Quit tray leaves relay running.
                invoke(cli, "start", "--port", "0", success=True)
                row = self.status()
                self.assertEqual(peer.calls.count("loadModel"), 0)
                post(self.h, 0x10, 0, 0)  # WM_CLOSE quits tray only
                wait(lambda: not exists(self.h))
                wait_exit(self.owner)
                self.assertEqual(self.status()["run_id"], row["run_id"])

                # 6. Direct GUI launch while a stream is held + clean stop drain.
                self.open_tray(gui=True)
                client = Client(row["listener"], cli.parent)
                peer.fault = "hold"
                with client.send("fast", stream=True).getresponse() as response:
                    prefix = response.read(17)
                    stopper = subprocess.Popen([cli, "stop", "--run", row["run_id"]],
                                               stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                    wait(lambda: self.status()["draining"], 2)
                    query(self.h, 0)  # Tray remains responsive while relay drains
                    self.assertNotIn("unloadModel", peer.calls)
                    peer.release.set()
                    self.assertEqual(prefix + response.read(), EVENTS)
                    self.assertEqual(stopper.wait(timeout=12), 0)
                post(self.h, 0x10, 0, 0)
                wait(lambda: not exists(self.h))
                wait_exit(self.owner)
                if self.tray_proc is not None:
                    self.assertEqual(self.tray_proc.wait(timeout=6), 0)
                    self.tray_proc = None
                self.assertEqual(peer.calls.count("unloadModel"), 1)
                self.assertIsNone(peer.info)
            finally:
                peer.release.set()
                if self.h and pid(self.h) == self.owner:
                    def closed():
                        if pid(self.h) != self.owner:
                            return True
                        post(self.h, 0x10, 0, 0)
                        return False
                    wait(closed, 12)
                if self.owner:
                    wait_exit(self.owner)
                if self.tray_proc is not None:
                    if self.tray_proc.poll() is None:
                        self.tray_proc.wait(timeout=6)
                    self.tray_proc = None
                listing = subprocess.run([cli, "status", "--json"], capture_output=True, timeout=6)
                if listing.returncode == 0 and listing.stdout.strip().startswith(b"{"):
                    run = json.loads(listing.stdout)
                    invoke(cli, "stop", "--run", run["run_id"], success=True)


if __name__ == "__main__":
    unittest.main()
