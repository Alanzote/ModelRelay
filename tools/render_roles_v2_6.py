"""Render the reviewed v2.6 role bundle offline into a new directory."""

import argparse
import hashlib
import json
from pathlib import Path
import stat

ROOT = Path(__file__).absolute().parents[1]
SOURCE = ROOT / "roles" / "v2.6"
# Review and refresh these pins together when revising the release.
PINS = {
    ".gitattributes": "a79691a93b46e49ce460c26ef22afcc03d6eca1e63bf2edbc20e96159510f6c9",
    "architect.md": "7e8b360aeabebb88db98e6aa5a3fccbc996b6abcaa3ac1e0c3586dc7e21050dc",
    "coordinator.md": "4611849d32a5034bb8789d542233ea85bdfbd37b5ab941f10f06817d01292304",
    "developer.md": "e5a25786ddf42e5f0707f55d0530c8743bc2911d76400ac0c9cb929f61d642d6",
    "dispatch.md": "c1c984bda870751ce3c8b25c32e6a68dfc341719c60a52e9bd27621165273408",
    "routes.json": "c643e6315cdd95abceb085701613765269f219aed48439e86a7b8eabcb58f787",
    "shared.md": "313afa56d062abdee058fb99d781d5da2790fd73a63b2efbfcbbff8667a76a03",
    "t3-opencode.md": "43fdb705244999d52791e0b8e795e36bfbec16fcef0228818e2b1806386479a2"
}
ROLES = ("architect", "coordinator", "developer")
DESCRIPTIONS = {
    "architect": "Plan and verify batches or perform delegated read-only research.",
    "coordinator": "Dispatch ready tasks and verify all worker results before completion.",
    "developer": "Implement one assigned task and report changes and check results.",
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def checked_stat(path):
    info = path.lstat()
    if stat.S_ISLNK(info.st_mode) or (
        getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    ):
        raise ValueError(f"linked path: {path}")
    return info


def check_directory(path):
    if ".." in path.parts:
        raise ValueError("parent traversal is unsupported")
    for part in (*reversed(path.parents), path):
        if not stat.S_ISDIR(checked_stat(part).st_mode):
            raise ValueError(f"expected directory: {part}")


def read_sources():
    check_directory(SOURCE)
    if {p.name for p in SOURCE.iterdir()} != PINS.keys():
        raise ValueError("unexpected or missing v2.6 source")
    sources = {}
    for name, pin in PINS.items():
        path = SOURCE / name
        info = checked_stat(path)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise ValueError(f"expected unlinked regular file: {name}")
        data = path.read_bytes()
        if digest(data) != pin:
            raise ValueError(f"v2.6 source hash mismatch: {name}")
        sources[name] = data.decode("utf-8")
    return sources


def unique_mapping(pairs):
    if len(dict(pairs)) != len(pairs):
        raise ValueError("duplicate route key")
    return dict(pairs)


def render(output):
    check_directory(output.parent)
    if output == SOURCE or SOURCE in output.parents or output.is_reserved():
        raise ValueError("invalid destination")
    sources = read_sources()
    # The pinned JSON fixes the exact supported full IDs for this release.
    routes = json.loads(sources["routes.json"], object_pairs_hook=unique_mapping)
    if (not isinstance(routes, dict) or set(routes) != set(ROLES) | {"research"}
            or routes["coordinator"] != routes["developer"]
            or routes["architect"] == routes["developer"]
            or routes["research"] != dict.fromkeys(("coordinator", "architect"), routes["architect"])):
        raise ValueError("invalid role assignments")

    binding, dispatch = sources["t3-opencode.md"].split("\n# Native T3 dispatch\n")
    files = {}
    # Render the leaf first so the Architect can carry both child hashes.
    for role in reversed(ROLES):
        name = f"modelrelay-{role}"
        sections = [
            f"---\nname: {name}\ndescription: {DESCRIPTIONS[role]}\n---\n",
            f"ModelRelay v2.6 | Active role: {role.title()}\n",
            sources["shared.md"],
            binding,
            "## Route table\n\nImplementation\n\n" + "".join(
                f"- {key.title()}: {routes[key]}\n" for key in ROLES
            ) + "\nResearch only (no Developer)\n\n" + "".join(
                f"- Research {key.title()}: {routes['research'][key]}\n"
                for key in ("architect", "coordinator")
            ),
            sources[f"{role}.md"],
        ]
        if role != "developer":
            wait = "AWAITING_BATCH_RESULT" if role == "architect" else "AWAITING_REMAINING_TASKS"
            sections.append("# Native T3 dispatch\n" + dispatch.replace("WAIT_TOKEN", wait))
            sections.append(sources["dispatch.md"])
        if role == "architect":
            sections.append("## Child release hashes (SHA-256)\n\n" + "".join(
                f"{path} {digest(data)}\n" for path, data in sorted(files.items())
            ))
        files[f"{name}/SKILL.md"] = "\n".join(sections).encode("utf-8")

    manifest = {
        "version": "v2.6",
        "binding": "t3-opencode",
        "routes": routes,
        "inputs": {f"roles/v2.6/{key}": pin for key, pin in PINS.items()},
        "outputs": {key: digest(data) for key, data in files.items()},
    }
    manifest["inputs"]["tools/render_roles_v2_6.py"] = digest(Path(__file__).read_bytes())
    files["manifest.json"] = (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode()
    output.mkdir()
    for relative, data in files.items():
        path = output / relative
        if path.parent != output:
            path.parent.mkdir()
        with path.open("xb") as stream:
            stream.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, metavar="OUTPUT")
    args = parser.parse_args()
    try:
        render(args.output.absolute())
    except (OSError, ValueError) as error:
        parser.error(str(error))
