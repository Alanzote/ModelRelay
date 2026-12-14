"""One reviewed Windows qualification window. Use only on an isolated host.

Append .consumed and .stop to the full plan filename. The former is permanent,
the latter is an operator-created stop signal. Neither grants recovery authority.
"""
import argparse
import asyncio
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import stat
import subprocess
import sys
import time

HOST = "127.0.0.1"
CHUNK = 32768
MAX_PAIRS = 16
ACKS = ("exclusive_use", "accept_identifier_unload_race", "accept_experimental_idle")
FIELDS = {"cli", "cli_sha256", "directory", "relay_sha256", "port", "requests",
          "seconds", "expires_unix", *ACKS}


def require(condition):
    if not condition:
        raise ValueError("blocked")


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs))
    return result


class LinkedFileError(ValueError):
    pass


def check_node(path, directory):
    info = path.lstat()
    require(not info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT)
    if directory:
        require(stat.S_ISDIR(info.st_mode))
    else:
        require(stat.S_ISREG(info.st_mode))
        if info.st_nlink != 1:
            raise LinkedFileError()


def checked(path, directory=False):
    require(path.is_absolute() and re.fullmatch(r"[a-zA-Z]:", path.drive))
    for part in path.parts[1:]:
        require(not Path(part).is_reserved() and ":" not in part and not part.endswith((" ", ".")))
    for parent in reversed(path.parents):
        check_node(parent, True)
    check_node(path, directory)
    return path


def absent(path):
    try:
        path.lstat()
    except FileNotFoundError:
        return True
    return False


def pin(path, expected):
    digest = hashlib.sha256()
    with checked(path).open("rb") as stream:
        for chunk in iter(lambda: stream.read(1048576), b""):
            digest.update(chunk)
    require(digest.hexdigest() == expected)


def review(path, digest):
    with checked(path).open("rb") as stream:
        raw = stream.read(65537)
    require(len(raw) <= 65536 and hashlib.sha256(raw).hexdigest() == digest)
    plan = json.loads(raw.decode("utf-8"), object_pairs_hook=unique)
    require(type(plan) is dict and plan.keys() == FIELDS)
    require(all(plan[key] is True for key in ACKS))
    for key in ("port", "requests", "seconds", "expires_unix"):
        require(type(plan[key]) is int)
    require(plan["port"] in (0, 1236) and 1 <= plan["requests"] <= 32)
    require(10 <= plan["seconds"] <= 1800 and time.time() < plan["expires_unix"])
    for key in ("cli", "directory", "cli_sha256", "relay_sha256"):
        require(type(plan[key]) is str)
    cli = Path(plan["cli"])
    require(cli.suffix.lower() == ".exe")
    pin(cli, plan["cli_sha256"])
    root = checked(Path(plan["directory"]), True)
    require(absent(root / ".modelrelay"))
    pin(root / "relay.json", plan["relay_sha256"])
    # Inspect the staged package without following junctions on Python 3.9.
    pending = [root]
    while pending:
        for entry in pending.pop().iterdir():
            info = entry.lstat()
            directory = stat.S_ISDIR(info.st_mode)
            check_node(entry, directory)
            if directory:
                pending.append(entry)
    return plan


async def pump(reader, writer):
    while True:
        data = await reader.read(CHUNK)
        if not data:
            return
        writer.write(data)
        await writer.drain()


async def forward(client, port):
    writers = []
    tasks = []
    try:
        downstream, reply = await asyncio.open_connection(sock=client, limit=CHUNK)
        writers.append(reply)
        upstream, send = await asyncio.wait_for(
            asyncio.open_connection(HOST, port, family=socket.AF_INET, limit=CHUNK), 3)
        writers.append(send)
        upload = asyncio.create_task(pump(downstream, send))
        download = asyncio.create_task(pump(upstream, reply))
        tasks = [upload, download]
        done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        # Client EOF is cancellation. Never wait for another response byte.
        # On clean upstream EOF flush the final response before closing.
        if download in done and upload not in done:
            download.result()
            reply.close()
            await reply.wait_closed()
    except (OSError, asyncio.TimeoutError):
        pass
    finally:
        for task in tasks:
            task.cancel()
        for writer in writers:
            writer.transport.abort()
        if not writers:
            client.close()
        await asyncio.gather(*tasks, return_exceptions=True)


async def serve(listener, child):
    line = await child.stdout.readline()
    match = re.fullmatch(rb"qualification http://127\.0\.0\.1:([1-9][0-9]{0,4})\r?\n", line)
    require(match)
    upstream = int(match[1])
    # Match the owned child's shutdown hint without forwarding arbitrary stderr.
    hint = await asyncio.wait_for(child.stderr.readline(), 3)
    run = re.match(rb"Run ([0-9]+-[a-f0-9]{16}) \| ", hint)
    require(run and int(run[1].split(b"-")[0]) == child.pid)
    port = listener.getsockname()[1]
    require(upstream <= 65535 and upstream != port and child.returncode is None)
    listener.listen(MAX_PAIRS)
    print(json.dumps({"ready": True, "port": port, "upstream_port": upstream,
                      "pid": child.pid, "run_id": run[1].decode("ascii")}), flush=True)
    loop = asyncio.get_running_loop()
    active = set()

    def finished(task):
        active.discard(task)
        if not task.cancelled() and task.exception() is not None:
            listener.close()

    try:
        while child.returncode is None:
            client, _ = await loop.sock_accept(listener)
            if len(active) >= MAX_PAIRS or child.returncode is not None:
                client.close()
                continue
            task = asyncio.create_task(forward(client, upstream))
            active.add(task)
            task.add_done_callback(finished)
    finally:
        listener.close()
        for task in active:
            task.cancel()
        await asyncio.gather(*active, return_exceptions=True)


async def window(path, digest):
    plan = review(path, digest)
    stop = path.with_name(path.name + ".stop")
    consumed = path.with_name(path.name + ".consumed")
    argv = [plan["cli"], "qualify", plan["directory"], plan["relay_sha256"],
            str(plan["requests"]), str(plan["seconds"]),
            *("--" + key.replace("_", "-") for key in ACKS)]
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
        listener.setblocking(False)
        listener.bind((HOST, plan["port"]))
        require(absent(stop) and time.time() < plan["expires_unix"])
        with consumed.open("xb") as receipt:
            receipt.write(digest.encode("ascii") + b"\n")
            receipt.flush()
            os.fsync(receipt.fileno())
        require(absent(stop) and time.time() < plan["expires_unix"])
        deadline = time.monotonic() + plan["seconds"]
        child = await asyncio.create_subprocess_exec(
            *argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, limit=512, creationflags=subprocess.CREATE_NO_WINDOW)
        server = asyncio.create_task(serve(listener, child))
        try:
            while (absent(stop) and time.time() < plan["expires_unix"]
                   and time.monotonic() < deadline):
                done, _ = await asyncio.wait([server], timeout=0.05)
                if child.returncode == 0:
                    # A verified second-terminal stop drained the upstream.
                    if done:
                        server.result()
                    break
                require(child.returncode is None)
                require(not done)
        finally:
            # Windows must cancel the outstanding AcceptEx before closing its handle.
            server.cancel()
            if child.returncode is None:
                try:
                    child.terminate()
                except ProcessLookupError:
                    pass
            await asyncio.gather(server, return_exceptions=True)
            # Drain the CLI status pipe before the Proactor event loop closes.
            await asyncio.wait_for(child.communicate(), 5)


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--plan", required=True, type=Path)
    parser.add_argument("--sha256", required=True)
    args = parser.parse_args()
    require(sys.platform == "win32" and sys.version_info >= (3, 9))
    asyncio.run(window(args.plan.absolute(), args.sha256))


if __name__ == "__main__":
    try:
        main()
    except LinkedFileError:
        sys.exit("qualification window blocked: hard-linked file. Stage standalone copies "
                 "including the CLI, then review a fresh plan.")
    except (Exception, KeyboardInterrupt):
        sys.exit("qualification window blocked or interrupted")
