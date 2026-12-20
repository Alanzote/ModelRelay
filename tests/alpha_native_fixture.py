"""Create an isolated project for a manual T3 Coordinator handoff, without dispatch."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import uuid


def prepare(alpha):
    version = "v3-alpha" if alpha else "v2.7"
    renderer = "v3_alpha4" if alpha else "v2_7"
    root = Path(tempfile.mkdtemp(prefix="MRTrial-"))
    repo = root / "repo"
    repo.mkdir()
    subprocess.run([sys.executable, "-B", "tools/render_roles_"+renderer+".py", root/"bundle"],check=True)
    skills = repo / ".opencode/skills"
    for role in ("developer","coordinator"):
        shutil.copytree(root/"bundle"/("modelrelay-"+role),skills/("modelrelay-"+role))
    hashes = {p.parent.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in skills.glob("*/SKILL.md")}
    for name in ["agent","verify"]:
        filename = "modelrelay-"+name+".exe"
        shutil.copyfile(Path("target/release")/filename,root/filename)
    (repo/".gitignore").write_text(".opencode/\n")
    (repo/"input.txt").write_text("19 + 23")
    def git(*args):
        return subprocess.check_output(["git",*args],cwd=repo,stderr=subprocess.DEVNULL,text=True).strip()
    git("init","-q")
    git("add",".")
    git("-c","user.name=Test","-c","user.email=test@example.invalid","commit","-qm","base")
    batch="Trial"+uuid.uuid4().hex[:8]
    head=git("rev-parse","HEAD")
    tasks=[]
    for i,(source,dest) in enumerate([("input.txt","answer.txt"),("answer.txt","double.txt")],1):
        operation=dict(op="create",path=dest)
        objective=f"Read {source} once. "+("Compute the sum." if i==1 else "Double its integer.")+f" Create only {dest} containing the resulting digits, verify by reading back. No Git changes beyond the new file."
        spec=dict(operations=[operation],checks=["readback"],deliverables=[dest])
        if alpha:
            tasks.append(dict(id=f"T{i}",objective=objective,needs=[dest],dependencies=[] if i==1 else [["T1","verified"]],**spec))
        else:
            tasks.append(dict(reference=f"{batch}/T{i}/1",schema=version,baseline=head,role="developer",
                              route="modelrelay/developer",skillHash=hashes["modelrelay-developer"],needs=[operation],
                              protected=["input.txt"],inputs=["input.txt"],dependencies=[] if i==1 else [[batch+"/T1/1","prior"]],
                              workMinutes=30,batchMinutes=75,attempts=1,justification="",**spec))
    plan=dict(schema=version,baseline=head,protected=["input.txt"],batch=batch,tasks=tasks) if alpha else tasks
    (root/"plan.json").write_text(json.dumps(plan))
    print(json.dumps(dict(root=str(root),batch=batch,hashes=hashes)))


if __name__=="__main__":
    assert sys.argv[1] in ("v2.7","v3-alpha")
    prepare(sys.argv[1]=="v3-alpha")
