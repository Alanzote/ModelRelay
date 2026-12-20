"""Expose the standalone verifier in an existing user PATH directory."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import tempfile

NAME = "modelrelay-verify.exe"
ROOT = Path(__file__).resolve().parents[1]


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def check(path, directory=False, build=False):
    info = path.lstat()
    require(not stat.S_ISLNK(info.st_mode) and
            not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            "linked path")
    require(stat.S_ISDIR(info.st_mode) if directory else
            stat.S_ISREG(info.st_mode) and (build or info.st_nlink == 1), "unsafe file type")


def digest(path, *, build=False):
    # Cargo hardlinks release binaries into deps. Only accept this on read-only input.
    check(path, build=build)
    return hashlib.sha256(path.read_bytes()).hexdigest()


def manage(action, source, directory, expected):
    for part in (*reversed(directory.parents), directory):
        check(part, True)
    require(directory in [Path(p.strip('"')) for p in os.get_exec_path() if p],
            "user bin must already be on PATH")
    target = directory / NAME
    receipt = directory / (NAME + ".modelrelay.json")
    existing = shutil.which(Path(NAME).stem) or shutil.which(NAME)
    require(not existing or Path(existing) == target, "another verifier shadows this command")
    if os.path.lexists(receipt):
        check(receipt)
        record = json.loads(receipt.read_bytes())
        require(record == dict(version=1, path=str(target), sha256=digest(target)),
                "receipt or installed binary changed")
        if action == "remove":
            require(record["sha256"] == expected, "review installed digest before removal")
            target.unlink()
            receipt.unlink()
            return "removed"
        require(record["sha256"] == digest(source, build=True), "remove reviewed prior version first")
        return "current"
    require(not os.path.lexists(target), "unowned verifier")
    require(action != "remove", "no installation receipt")
    pin = digest(source, build=True)
    if action == "plan":
        return f"create {target} and {receipt} from {source} SHA256 {pin}"
    require(pin == expected, "source differs from approved digest")
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        staged = Path(tmp) / NAME
        shutil.copyfile(source, staged)
        require(digest(staged) == pin, "staged digest mismatch")
        data = json.dumps(dict(version=1, path=str(target), sha256=pin))
        # Windows rename refuses an existing destination, including a racing writer.
        metadata = Path(tmp) / "receipt"
        metadata.write_text(data, encoding="utf8")
        staged.rename(target)
        try:
            metadata.rename(receipt)
        except OSError:
            if digest(target) == pin:
                target.unlink()
            raise
    return "installed"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("plan", "install", "remove"))
    parser.add_argument("--sha256", default="")
    parser.add_argument("--agent", action="store_true", help="Select the standalone Alpha agent CLI")
    args = parser.parse_args()
    if args.agent:
        NAME = "modelrelay-agent.exe"
    try:
        require(os.name == "nt", "Windows only")
        print(manage(args.action, ROOT / "target/release" / NAME,
                     Path.home() / ".local/bin", args.sha256.lower()))
    except (ValueError, OSError) as error:
        parser.error(str(error))
