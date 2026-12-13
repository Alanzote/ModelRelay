"""Check local v1 declarations against a trusted manifest pin and expectation.

Requires stable local files. Does not establish authorship, timing or permission.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys


ROOT = Path(__file__).absolute().parents[1]
ROLES = ("Architect", "Coordinator", "Developer")
SKILLS = {role: f"modelrelay-{role.lower()}/SKILL.md" for role in ROLES}
ROUTES = "roles/v1/routes.json"
ROUTES_PIN = "5d36f799df40ca59678cb9a276673fca69edf1019482f7acd7b90dc9049ccddf"
INPUTS = (
    "tools/render_roles.py", ROUTES, "roles/v1/.gitattributes",
    "roles/v1/shared.md", "roles/v1/t3-opencode.md",
    *(f"roles/v1/{role.lower()}.md" for role in ROLES),
)
IDS = ("batchId", "taskId", "attemptId")
FIELDS = {"contractVersion", "contractSha256", "role", "route", *IDS}
MAX_RECEIPTS = 64


def require(condition):
    if not condition:
        raise ValueError


def checked_stat(path):
    info = path.lstat()
    require(not stat.S_ISLNK(info.st_mode))
    require(not (getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT))
    return info


def read_local(path, limit):
    require(".." not in path.parts)
    if os.name == "nt":
        # Exclude UNC/device namespaces, drive-relative paths and alternate streams.
        require(not path.drive or re.fullmatch(r"[A-Za-z]:", path.drive) and path.root)
        for part in path.parts:
            if part != path.anchor:
                require(":" not in part and not part.endswith((" ", ".")))
                require(not Path(part).is_reserved())
    path = path.absolute()
    for parent in reversed(path.parents):
        require(stat.S_ISDIR(checked_stat(parent).st_mode))
    before = checked_stat(path)
    require(stat.S_ISREG(before.st_mode) and before.st_nlink == 1 and before.st_size <= limit)
    with path.open("rb") as stream:
        opened = os.fstat(stream.fileno())
        require(os.path.samestat(before, opened) and opened.st_nlink == 1)
        data = stream.read(limit + 1)
    require(len(data) == before.st_size)
    return data


def unique_object(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def parse(data):
    return json.loads(data.decode("utf-8"), object_pairs_hook=unique_object)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def verify_bundle(bundle, pin):
    require(re.fullmatch(r"[0-9a-f]{64}", pin))
    raw = read_local(bundle / "manifest.json", 65536)
    require(digest(raw) == pin)
    manifest = parse(raw)

    # Construct the entire expected schema from fixed paths. No manifest value
    # is ever interpreted as a filesystem path.
    inputs = {}
    for name in INPUTS:
        data = read_local(ROOT / name, 1024 * 1024)
        inputs[name] = digest(data)
        if name == ROUTES:
            require(inputs[name] == ROUTES_PIN)
            routes = parse(data)
    outputs = {name: digest(read_local(bundle / name, 1024 * 1024))
               for name in SKILLS.values()}
    require(manifest == {
        "version": "v1", "binding": "t3-opencode", "inputs": inputs,
        "routes": routes, "outputs": outputs,
    })
    return routes, outputs


def record(filename):
    obj = parse(read_local(Path(filename), 4096))
    require(isinstance(obj, dict) and obj.keys() == FIELDS)
    require(all(isinstance(value, str) for value in obj.values()))
    return obj


def verify(args):
    require(4 <= len(args) <= 3 + MAX_RECEIPTS)
    bundle, pin, expectation, *receipts = args
    routes, outputs = verify_bundle(Path(bundle), pin)
    expected = record(expectation)
    role = expected["role"]
    require(expected["contractVersion"] == "v1" and role in SKILLS)
    require(expected["contractSha256"] == outputs[SKILLS[role]])
    require(expected["route"] == routes[role.lower()])
    for key in IDS:
        require(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,95}", expected[key]))
    for filename in receipts:
        require(record(filename) == expected)
        require(not os.path.samefile(filename, expectation))
    return len(receipts) - 1


if __name__ == "__main__":
    try:
        duplicates = verify(sys.argv[1:])
    except (OSError, ValueError, RecursionError, OverflowError):
        sys.exit("Receipt verification blocked.")
    print(json.dumps({"verified": True, "duplicates": duplicates}, separators=(",", ":")))
