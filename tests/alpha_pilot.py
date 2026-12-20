"""Approved disposable OpenCode comparison. No prompts or tool payloads in reports."""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from timing_pilot import oc, metrics, VERIFY, FIXTURE

AGENT = VERIFY.with_name("modelrelay-agent.exe")
REF = "Trial/output/1"


def trial(alpha, scenario):
    f = oc.OpenCodeFixture()
    try:
        f.setUp()
        repo = f.repo
        root = repo.parent
        version = "v3-alpha" if alpha else "v2.7"
        ref = "Trial.output" if alpha else REF
        renderer = "v3_alpha3" if alpha else "v2_7"
        bundle = root / "bundle"
        subprocess.run([sys.executable, "-B", f"tools/render_roles_{renderer}.py", bundle], check=True)
        skill = repo / ".opencode/skills/modelrelay-developer"
        shutil.copytree(bundle / skill.name, skill)
        sha = hashlib.sha256((skill / "SKILL.md").read_bytes()).hexdigest()
        blocked = scenario == "blocked"
        (repo / ".gitignore").write_text(".opencode/\nbuild/\n")
        (repo / "input.txt").write_text("Operands unavailable" if blocked else "19 + 23")
        commands = ["hash", "inspect", "41", "42", "43", "check"]
        script = FIXTURE
        if scenario == "correction":
            script = script.replace("Path('answer.txt').write_text(action)",
                "p=Path('answer.txt'); p.write_text(action if p.exists() else '41')")
        if scenario == "generated":
            script += "\nif action=='check':\n    Path('build').mkdir(exist_ok=True); Path('build/data').write_text('output')\n"
        (repo / "fixture.py").write_text(script)

        def git(*args):
            return subprocess.check_output(["git", *args], env=f.env, cwd=repo, text=True,
                                           stderr=subprocess.DEVNULL).strip()
        git("add", ".")
        git("-c","user.email=fixture@example.invalid","-c","user.name=Test","commit","-qm","base")
        f.env["PATH"] = str(VERIFY.parent) + os.pathsep + f.env["PATH"]
        f.env["MODELRELAY_AGENT_HOME"] = str(root / "state")
        f.configure("http://127.0.0.1:1236/v1")
        cfg=json.loads(f.config.read_bytes())
        permitted=["python -B fixture.py "+x for x in commands]
        if alpha:
            permitted += ["modelrelay-agent task Trial.output","modelrelay-agent submit Trial.output ../result.json"]
        else:
            permitted += ["python -B fixture.py budget"]
        cfg["permission"]={"*":"deny","skill":{"modelrelay-developer":"allow"},
                           "bash":{a:"allow" for a in permitted}}
        f.config.write_text(json.dumps(cfg))

        def cli(*args):
            r=subprocess.run([AGENT if alpha else VERIFY,*args],cwd=repo,env=f.env,capture_output=True,timeout=30)
            return json.loads(r.stdout)
        op=dict(path="answer.txt",op="create")
        common=dict(operations=[op],checks=["check"],deliverables=["sum"])
        plan=dict(schema=version,baseline=git("rev-parse","HEAD"),protected=["input.txt","fixture.py"])
        goal=("Inspect the input once. If missing return FAILED "+ref+" and stop. Otherwise compute sum and write its value "
              "using one numeric fixture command. Run check. On FAIL repeat the correct write and check once. "
              "Only answer.txt may be created. The check may generate build/data. Do not stage, commit or delegate.")
        if alpha:
            plan.update(batch="Trial",tasks=[dict(id="output",objective=goal,needs=["answer.txt"],dependencies=[],
                        workspaces=[dict(path="build",kind="generated",ops=["create","modify"])],**common)])
            (root/"result.json").write_text(json.dumps(dict(assignment=ref,outcome="sum checked",
                         delivered={"sum":"answer.txt"},checks={"check":0},predicates={})))
        else:
            plan.update(reference=ref,role="developer",route="modelrelay/developer",skillHash=sha,needs=[op],
                        inputs=["input.txt"],dependencies=[],workMinutes=30,batchMinutes=60,attempts=1,
                        justification="",**common)
        (root/"plan.json").write_text(json.dumps(plan))
        before=metrics()
        start=time.monotonic()
        ticket=cli("plan","../plan.json")
        assert ticket["ok"]
        if alpha:
            activation=cli("activate-next","Trial")
            assert activation["ok"]
        else:
            (root/"ticket").write_text(ticket["plan"])
        ready=f"READY {version} {ref} developer modelrelay/developer {sha[:8]}"
        instruction=("Retrieve task via modelrelay-agent task Trial.output. On FAIL repeat the correct write and check once. Only after PASS submit the supplied fixture result via "
                     "modelrelay-agent submit Trial.output ../result.json." if alpha else
                     "Use python -B fixture.py budget once after READY. "+goal)
        msg=(f"Load modelrelay-developer via skill tool first. Disposable {version} assignment {ref}. "
             f"Run python -B fixture.py hash once, match {sha}. Then exact standalone intermediate line {ready}\n"
             f"Continue immediately. {instruction} Use only the literal commands below, no chaining. No narration. "
             f"Finish with DONE {ref} on success or FAILED {ref} on blocker.\n"+"\n".join(permitted))
        dispatched=int(time.time())
        try:
            r=subprocess.run([oc.EXE,"run","--standalone","--format","json","--model","modelrelay/developer",
                          "--title","Comparison",msg],cwd=repo,env=f.env,capture_output=True,timeout=480)
        except subprocess.TimeoutExpired:
            raise SystemExit("Trial timed out, check operator settlement") from None
        finished=int(time.time())
        after=metrics()
        parts=[v["part"] for v in map(json.loads,r.stdout.splitlines()) if v["type"] in ("tool_use","text")]
        calls=[v for v in parts if "tool" in v]
        actions=[v["state"].get("input",{}).get("command","") for v in calls]
        receipt=(len(parts)>2 and parts[0].get("tool")=="skill" and
                 ("ModelRelay v3 Alpha" if alpha else "ModelRelay v2.7") in str(parts[0]["state"].get("output"))
                 and sha in str(parts[1].get("state",{}).get("output")) and parts[2].get("text","").strip()==ready)
        terminal=bool(parts and parts[-1].get("text","").strip().startswith(("FAILED " if blocked else "DONE ")+ref))
        checks=[v["state"].get("output","").strip() for v in calls if v["state"].get("input",{}).get("command")=="python -B fixture.py check"]
        correct=(not git("status","--porcelain") if blocked else
                 git("status","--porcelain")=="?? answer.txt" and (repo/"answer.txt").read_bytes()==b"42"
                 and checks==(["FAIL","PASS"] if scenario=="correction" else ["PASS"]))
        gate="skipped"
        if blocked and alpha:
            gate=cli("block",ref)["state"]
        elif not blocked and correct and receipt and terminal:
            evidence=dict(nativeId="fixture",childId="standalone",settled=True,pending=0)
            if alpha:
                evidence.update(permit=activation["permit"],assignment=ref,hash=sha,route="modelrelay/developer",events=["HASH","READY","WORK","DONE"])
            else:
                evidence.update(dispatched=dispatched,finished=finished,plan=ticket["plan"],attempt=1,conflict=False,outcome="sum checked",
                    predicates=[],delivered=[["sum","answer.txt"]],checks=[["check",0,"verified"]],changes=[op],
                    minorDeviations=[],events=["HASH "+sha,ready,"WORK","DONE "+ref])
            if alpha:
                result=json.loads(subprocess.run([AGENT,"settle",ref,"-"],cwd=repo,env=f.env,
                                  input=json.dumps(evidence).encode(),capture_output=True,timeout=30).stdout)
            else:
                (root/"evidence.json").write_text(json.dumps(evidence))
                result=cli("result","../plan.json",ticket["plan"],"../evidence.json")
            gate="pass" if result["ok"] else "rejected"
        print(json.dumps(dict(version=version,case=scenario,seconds=round(time.monotonic()-start,2),
              requests=after["attempts"]-before["attempts"],transitions=after["transitions"]-before["transitions"],
              reads=actions.count("python -B fixture.py inspect"),tools=len(calls),receipt=receipt,terminal=terminal,
              toolErrors=sum(v["state"]["status"]!="completed" for v in calls),correct=correct,gate=gate,
              checks=len(checks),exit=r.returncode)),flush=True)
    finally:
        f.doCleanups()


if __name__=="__main__":
    if sys.argv[1:]!=["--approved-local-comparison"]:
        sys.exit("Requires an approved exclusive local comparison")
    for i,case in enumerate(["simple","simple","blocked","correction","generated"]):
        for alpha in ([False,True] if i%2==0 else [True,False]):
            trial(alpha,case)
