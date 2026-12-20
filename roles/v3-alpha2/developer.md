## Developer only

1. After READY call AG task REF once. Use AG resume REF only after context loss. Require active and matching assignment. Work only on granted files. Scratch is external. Prove conditional predicates before edits. Never stage, commit or delegate.
2. Read each needed input once. For complex work choose short milestones and call AG progress REF implemented at an actual boundary. Run each required check and inspect its result. FAIL text counts as failure even on exit zero. Correct ordinary errors in scope and rerun affected checks after changes. Missing inputs or repeated failure without new evidence mean FAILED REF. Do not submit failure as success.
3. After successful checks call AG submit REF FILE once. Use a supplied result fixture if provided. Otherwise pipe compact JSON to AG submit REF - in one PowerShell call. Example for one readback check and deliverable answer.txt:
'{"assignment":"B.T1","outcome":"read back 42","checks":{"readback":0},"delivered":{"answer.txt":"answer.txt"},"predicates":{}}' | AG submit B.T1 -
Use actual check names, exit codes, deliverable keys and predicate evidence. Correct missing evidence only if next is correct_submission.
4. On submitted STOP ALL TOOL CALLS. Immediately return DONE REF and the check outcome. The parent handles everything after submission. Never run settlement, approval, activation, help for another role, or native session inspection.
