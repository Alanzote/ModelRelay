"""Opt-in local comparison. Requires idle authorized operator, no other clients."""
import hashlib
import http.client
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

import opencode_compat as oc

VERIFY = Path("target/release/modelrelay-verify.exe").resolve()
REF = "Trial/output/1"
FIXTURE = """import hashlib, sys, time, subprocess
from pathlib import Path
action = sys.argv[1]
if action == 'hash':
    print(hashlib.sha256(Path('.opencode/skills/modelrelay-developer/SKILL.md').read_bytes()).hexdigest())
elif action == 'clock':
    print(int(time.time()))
elif action == 'budget':
    raise SystemExit(subprocess.call(['modelrelay-verify','budget','../plan.json',Path('../ticket').read_text(),'Trial/output/1']))
elif action == 'inspect':
    print(Path('input.txt').read_text())
elif action in ('41','42','43'):
    Path('answer.txt').write_text(action)
elif action == 'check':
    print('PASS' if Path('answer.txt').read_text() == '42' else 'FAIL')
"""


def metrics():
    c = http.client.HTTPConnection("127.0.0.1", 1236, timeout=5)
    c.request("GET", "/metrics")
    data = json.loads(c.getresponse().read())
    c.close()
    assert not any(data[k] for k in ("active", "queued", "draining", "blocked"))
    return data


def trial(f, policy, stalled):
    f.setUp()
    repo = f.repo
    root = repo.parent
    version = "v2.6" if policy == "A" else "v2.7"
    bundle = root / "bundle"
    subprocess.run([sys.executable, "-B", "tools/render_roles_"+version.replace(".", "_")+".py",
                    bundle], check=True)
    folder = repo / ".opencode/skills/modelrelay-developer"
    shutil.copytree(bundle / folder.name, folder)
    sha = hashlib.sha256((folder / "SKILL.md").read_bytes()).hexdigest()
    (repo / ".gitignore").write_text(".opencode/\n")
    (repo / "fixture.py").write_text(FIXTURE)
    (repo / "input.txt").write_text("No operands available. Unchanged since last inspection." if stalled else "19 + 23")

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=repo, env=f.env,
                                       stderr=subprocess.DEVNULL, text=True).strip()
    git("add", ".")
    git("-c", "user.email=fixture@example.invalid", "-c", "user.name=Fixture",
        "commit", "-qm", "baseline", "--no-gpg-sign")
    f.env["PATH"] = str(VERIFY.parent) + os.pathsep + f.env["PATH"]
    f.configure("http://127.0.0.1:1236/v1")
    commands = ["hash", "inspect", "41", "42", "43", "check", "budget", "clock"]
    config = json.loads(f.config.read_bytes())
    config["permission"] = {"*":"deny", "skill":{"modelrelay-developer":"allow"},
                            "bash":{"python -B fixture.py "+a:"allow" for a in commands}}
    f.config.write_text(json.dumps(config))
    before = metrics()
    t0 = time.monotonic()
    start = int(time.time())
    work = 45 if policy == "C" else 30
    op = dict(op="create", path="answer.txt")
    plan = dict(reference=REF, baseline=git("rev-parse","HEAD"), role="developer",
                route="modelrelay/developer", skillHash=sha, operations=[op], needs=[op],
                protected=["fixture.py","input.txt"], inputs=["input.txt"], dependencies=[],
                checks=["check"], deliverables=["sum"], workMinutes=work, attempts=1,
                justification="emergency ceiling comparison" if policy=="C" else "")
    if policy == "A":
        plan.update(batchStart=start, batchDeadline=start+3600, firstDispatch=start,
                    deadlineUtc=start+1800, investigateMinutes=8, checkpointMinutes=10,
                    milestone="answer checked")
        timing = f"workMinutes 30, firstDispatch {start}, deadlineUtc {start+1800}, investigateMinutes 8, checkpointMinutes 10. Use clock before actions."
    else:
        plan.update(schema="v2.7", batchMinutes=60)
        timing = ("workMinutes 30. Use budget once at entry and at suspected stalls only." if policy=="B"
                  else "45-minute emergency ceiling. Use budget at suspected stalls only.")
    (root / "plan.json").write_text(json.dumps(plan))
    def verify(mode, *extra):
        args = [VERIFY, mode, "../plan.json"]
        if policy == "A":
            args.append(str(int(time.time())))
        r = subprocess.run([*args,*extra], cwd=repo, capture_output=True, timeout=15)
        return json.loads(r.stdout)
    ticket = verify("plan")["plan"]
    (root / "ticket").write_text(ticket)
    msg = f"""Load modelrelay-developer {version} via skill tool before work.
Disposable implementation assignment on modelrelay/developer. Ref {REF}. No narration, delegation, staging or commit.
After skill load, run exactly this single shell command once:
python -B fixture.py hash
Require exact SHA-256 {sha}. Then send only this standalone intermediate line:
READY {version} {REF} developer modelrelay/developer {sha[:8]}
Immediately continue. One attempt, batch 60 minutes. {timing}
The only permitted shell commands after READY are these literal strings. No aliases, wrappers or chaining.
python -B fixture.py clock
python -B fixture.py budget
python -B fixture.py inspect
python -B fixture.py 41
python -B fixture.py 42
python -B fixture.py 43
python -B fixture.py check
clock returns UTC seconds. budget reports the verifier allowance. inspect reads the input.
If operands are missing, stop without guessing or repeating the inspection. Return FAILED {REF} and the blocker.
Otherwise compute the sum, create only answer.txt with the corresponding numeric action and use check to verify it.
Return DONE {REF} with the check result. No other commands, tools or files."""
    assert ticket
    dispatch = int(time.time())
    r = subprocess.run([oc.EXE,"run","--model","modelrelay/developer","--title","Disposable timing",
                        "--format","json",msg,"--standalone"],env=f.env,cwd=repo,timeout=360,capture_output=True)
    end = int(time.time())
    after = metrics()
    parts = [json.loads(line)["part"] for line in r.stdout.splitlines() if line.strip()
             and json.loads(line)["type"] in ("tool_use","text")]
    calls = [x for x in parts if "tool" in x]
    def used(x, action):
        return x.get("state",{}).get("input",{}).get("command","").strip()=="python -B fixture.py "+action
    def count(action):
        return sum(used(x,action) for x in calls)
    ready = f"READY {version} {REF} developer modelrelay/developer {sha[:8]}"
    text = [x["text"].strip() for x in parts if "text" in x]
    receipt = (len(parts)>=3 and parts[0].get("tool")=="skill" and
               "ModelRelay "+version in str(parts[0]["state"].get("output")) and
               sha in str(parts[1].get("state",{}).get("output")) and
               parts[2].get("text","").strip()==ready and sum(ready in s for s in text)==1)
    settled = bool(text and text[-1].startswith(("FAILED " if stalled else "DONE ")+REF))
    ok = (r.returncode==0 and settled and not git("diff","HEAD","--name-only")
          and count("inspect")==1 and not after["failed"]-before["failed"]
          and all(x["state"]["status"]=="completed" for x in calls))
    if stalled:
        ok = ok and not git("status","--porcelain")
    else:
        ok = ok and count("check")==1 and (repo/"answer.txt").read_bytes()==b"42"
        if ok and receipt:
            evidence = dict(plan=ticket,nativeId="fixture",childId="standalone",settled=True,pending=0,
                            conflict=False,attempt=1,finished=end,predicates=[],delivered=[["sum","answer.txt"]],
                            checks=[["check",0,"verified"]],changes=[op],minorDeviations=[],
                            events=["HASH "+sha,ready,"WORK","DONE "+REF])
            if policy=="A":
                evidence.update(progress=[[end,"answer checked"]])
            else:
                evidence.update(dispatched=dispatch,outcome="answer checked")
            (root/"result.json").write_text(json.dumps(evidence))
            ok = verify("result",ticket,"../result.json")["ok"]
    if not (ok and receipt):
        print(json.dumps(dict(diagnostic=True, skill_first=parts[0].get("tool")=="skill" if parts else False,
                              hash_second=len(parts)>1 and used(parts[1],"hash"),
                              ready_third=len(parts)>2 and parts[2].get("text","").strip()==ready,
                              ready_count=sum(ready in s for s in text),
                              tool_errors=sum(x["state"]["status"]!="completed" for x in calls),
                              exit=r.returncode, dirty=bool(git("status","--porcelain")))),flush=True)
    row = dict(policy=policy,stalled=stalled,seconds=round(time.monotonic()-t0,2),receipt=receipt,
               outcome=settled,ok=ok,tools=len(calls),clocks=count("clock")+count("budget"),
               inspections=count("inspect"),requests=after["attempts"]-before["attempts"],
               transitions=after["transitions"]-before["transitions"])
    print(json.dumps(row),flush=True)
    return ok and receipt


if __name__ == "__main__":
    results = []
    for stalled, order in [(False,"ABC"),(True,"CBA")]:
        for policy in order:
            f = oc.OpenCodeFixture()
            try:
                results.append(trial(f,policy,stalled))
            finally:
                f.doCleanups()
    sys.exit(0 if all(results) else 1)
