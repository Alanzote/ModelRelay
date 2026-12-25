"""Windows job lifetime regression. Run through isolated_controls.py --lifetime."""
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import subprocess
import sys
import unittest

from live_cli import invoke, package
from tray_windows import CLASS, find, image, kernel, pid, post, query, wait, wait_exit


def api(name, result, *args):
    fn = getattr(kernel, name)
    fn.argtypes, fn.restype = args, result
    return fn


create = api("CreateJobObjectW", w.HANDLE, w.LPVOID, w.LPCWSTR)
limits = api("SetInformationJobObject", w.BOOL, w.HANDLE, c.c_int, w.LPVOID, w.DWORD)
assign = api("AssignProcessToJobObject", w.BOOL, w.HANDLE, w.HANDLE)
member = api("IsProcessInJob", w.BOOL, w.HANDLE, w.HANDLE, c.POINTER(w.BOOL))


def in_job(handle, job=None):
    value = w.BOOL()
    if not member(handle, job, c.byref(value)):
        raise c.WinError(c.get_last_error())
    return bool(value.value)


def independent(process_id):
    handle = kernel.OpenProcess(0x1000, False, process_id)
    if not handle:
        raise c.WinError(c.get_last_error())
    try:
        return not in_job(handle)
    finally:
        kernel.CloseHandle(handle)


# The test owns the only job handle. Gate launch on stdin until assigned.
HELPER = """
import subprocess, sys, time
if sys.stdin.readline().strip() == 'go':
    for action in ('tray', 'start'):
        result = subprocess.run([sys.argv[1], action, '--port', '0'],
                                capture_output=True, timeout=20)
        if (result.returncode == 0) != (sys.argv[2] == 'allow'):
            sys.exit(2)
    print('ready', flush=True)
    time.sleep(60)
    sys.exit(99)  # distinguish a natural exit from job closure
"""


class Lifetime(unittest.TestCase):
    def test_job_close(self):
        self.assertIn(b"ModelRelay-test-", Path("crates/modelrelay-core/src/control.rs").read_bytes())
        self.assertFalse(find(CLASS))
        with package() as (peer, cli, _):
            try:
                for mode in ("deny", "allow"):
                    with self.subTest(mode=mode):
                        self.exercise(cli, mode)
                        if mode == "deny":
                            self.assertFalse(find(CLASS))
                            self.assertEqual((peer.sessions, peer.catalog_sessions), (0, 0))
                            self.assertFalse((cli.parent / "runs").exists())
            finally:
                tray_exe = cli.with_name("modelrelay-tray.exe")
                h = find(CLASS)
                if h and image(h) in (cli, tray_exe):
                    owner = pid(h)
                    post(h, 0x10, 0, 0)
                    wait(lambda: not find(CLASS))
                    wait_exit(owner)
                status = subprocess.run([cli, "status", "--json"], capture_output=True, timeout=6)
                if status.returncode == 0:
                    invoke(cli, "stop", "--run", json.loads(status.stdout)["run_id"], success=True)

    def exercise(self, cli, mode):
        # JOBOBJECT_EXTENDED_LIMIT_INFORMATION on Windows x64.
        self.assertEqual(c.sizeof(c.c_void_p), 8)
        info = c.create_string_buffer(144)
        c.c_uint32.from_buffer(info, 16).value = 0x2000 | (0x800 if mode == "allow" else 0)
        job = create(None, None)
        self.assertTrue(job)
        with subprocess.Popen([sys.executable, "-c", HELPER, cli, mode],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              creationflags=subprocess.CREATE_NO_WINDOW) as helper:
            try:
                self.assertTrue(limits(job, 9, info, c.sizeof(info)))
                self.assertTrue(assign(job, int(helper._handle)))
                self.assertTrue(in_job(int(helper._handle), job))
                helper.stdin.write(b"go\n")
                helper.stdin.flush()
                self.assertEqual(helper.stdout.readline().strip(), b"ready")
                self.assertIsNone(helper.poll())
                if mode == "allow":
                    tray_exe = cli.with_name("modelrelay-tray.exe")
                    h = find(CLASS)
                    self.assertEqual(image(h), tray_exe)
                    row = json.loads(invoke(cli, "status", "--json", success=True))
                    self.assertTrue(independent(pid(h)))
                    self.assertTrue(independent(row["pid"]))
            finally:
                helper.stdin.close()
                kernel.CloseHandle(job)
            # Windows can report zero when kill-on-close ends a process.
            self.assertNotEqual(helper.wait(timeout=5), 99)
            if mode == "allow":
                self.assertEqual(image(h), cli.with_name("modelrelay-tray.exe"))
                query(h, 0)  # WM_NULL must still be serviced
                after = json.loads(invoke(cli, "status", "--json", success=True))
                self.assertEqual(after["run_id"], row["run_id"])
                self.assertFalse(after["blocked"])


if __name__ == "__main__":
    unittest.main()
