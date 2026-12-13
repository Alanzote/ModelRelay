"""Check one offline handoff against stable receipt files and operator evidence.

The operator supplies the frozen assignment digest and preassigned dispatch
workerRef. This comparison cannot authenticate the native records.
"""

from pathlib import Path
import re
import sys

import verify_receipt as receipt
from verify_receipt import require


MAX_INPUT = 2 * 1024 * 1024
FIELDS = {"delivered", "assignmentSha256", "dispatch", "completion", "result"}


def normalize(text):
    require(isinstance(text, str))
    text = text.replace("\r\n", "\n")
    require("\r" not in text)
    return text


def check_delivery(bundle, expected, evidence):
    skill = receipt.read_local(bundle / receipt.SKILLS[expected["role"]], 1024 * 1024)
    require(receipt.digest(skill) == expected["contractSha256"])
    rendered = normalize(skill.decode("utf-8"))
    require(rendered.startswith("---\n"))
    _, delimiter, body = rendered[4:].partition("\n---\n")
    require(delimiter and body.strip())
    prefix = body.strip() + "\n\n"
    delivered = normalize(evidence["delivered"])
    require(delivered.startswith(prefix))
    assignment = delivered[len(prefix):]
    require(assignment and receipt.digest(assignment.encode("utf-8")) == evidence["assignmentSha256"])


def check_records(expected, evidence):
    dispatch = evidence["dispatch"]
    require(isinstance(dispatch, dict))
    worker = dispatch.get("workerRef")
    native = dispatch.get("nativeId")
    require(isinstance(worker, str) and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,255}", worker))
    require(isinstance(native, str) and re.fullmatch(r"[!-~]{1,1024}", native))
    common = {key: expected[key] for key in (*receipt.IDS, "route")}
    common["workerRef"] = worker
    require(dispatch == {**common, "nativeId": native})
    require(evidence["completion"] == {**dispatch, "status": "completed"})
    require(evidence["result"] == {**common, "status": "succeeded"})


def verify(args, stream):
    require(len(args) == 4)
    receipt.verify(args)
    expected = receipt.record(args[2])
    data = stream.read(MAX_INPUT + 1)
    require(len(data) <= MAX_INPUT)
    evidence = receipt.parse(data)
    require(isinstance(evidence, dict) and evidence.keys() == FIELDS)
    check_delivery(Path(args[0]), expected, evidence)
    check_records(expected, evidence)


if __name__ == "__main__":
    try:
        verify(sys.argv[1:], sys.stdin.buffer)
    except (OSError, ValueError, RecursionError, OverflowError):
        sys.exit("Handoff verification blocked.")
    print('{"verified":true}')
