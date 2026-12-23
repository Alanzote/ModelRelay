//! First-party T3 Code + OpenCode skill platform binding plugin (`t3-opencode`).
//! Uses `modelrelay-plugin-sdk`'s typed `SkillBindingPlugin` trait and stdio transport runner.
use modelrelay_plugin_sdk::skill_binding::{
    SkillBindingPayload, SkillBindingPlugin, serve_skill_binding,
};

const WORKER_MD: &str = "\
## Native tools

First tool is `skill` with name `modelrelay-ROLE`; wait for its result before running the second tool. Second tool (BEFORE emitting `READY`) must hash ONLY `.opencode/skills/modelrelay-ROLE/SKILL.md` once using PowerShell `(Get-FileHash .opencode/skills/modelrelay-ROLE/SKILL.md -Algorithm SHA256).Hash.ToLowerInvariant()` or the supplied hash fixture (never run `skill` and hash in parallel, and do not hash binaries or other files). Check `ModelRelay v3.3` and mapped route, and require full hash match. ONLY AFTER the hash matches, send the exact `READY` line from the dispatch as standalone commentary (no labels or markup), then immediately continue. Finish with `DONE` followed by the exact reference and short result, or `FAILED` followed by reference and blocker.
";

const DISPATCHER_MD: &str = "\
# Native T3 dispatch

Call `orchestrator_capabilities` once per dispatching thread. Complete all preparation, notes and external register updates BEFORE calling `delegate_task`. Then call `delegate_task` with `mode: \"async\"`, `isolation: \"shared\"`, target `providerInstanceId: \"opencode\"` and mapped model, and `clientRequestId` equal to the reference. Execute ZERO tool calls after `delegate_task` in the same turn—give one short natural update and end turn immediately. Wait for native wake. Use `task_status` once only for ambiguous completion or descendant settlement; map `delegate_task` `taskId` -> `native_id` and `childThreadId` -> `child_id` when calling `mr_settle`. No manual wake, polling or sleeps. A completed turn can still have pending work.
";

struct T3OpenCodeBinding;

impl SkillBindingPlugin for T3OpenCodeBinding {
    fn id(&self) -> &'static str {
        "t3-opencode"
    }

    fn binding(&self) -> Result<SkillBindingPayload, &'static str> {
        Ok(SkillBindingPayload {
            id: self.id().to_owned(),
            worker_md: WORKER_MD.to_owned(),
            dispatcher_md: DISPATCHER_MD.to_owned(),
        })
    }
}

fn main() {
    if serve_skill_binding(&T3OpenCodeBinding).is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_payload_contains_t3_and_opencode_handshake() {
        let payload = T3OpenCodeBinding.binding().unwrap();
        assert_eq!(payload.id, "t3-opencode");
        assert!(
            payload
                .worker_md
                .contains(".opencode/skills/modelrelay-ROLE/SKILL.md")
        );
        assert!(payload.worker_md.contains("ModelRelay v3.3"));
        assert!(
            payload
                .worker_md
                .contains("never run `skill` and hash in parallel")
        );
        assert!(payload.dispatcher_md.contains("orchestrator_capabilities"));
        assert!(payload.dispatcher_md.contains("delegate_task"));
        assert!(payload.dispatcher_md.contains("task_status"));
        assert!(payload.dispatcher_md.contains("childThreadId"));
        assert!(payload.dispatcher_md.contains("providerInstanceId"));
        assert!(
            payload
                .dispatcher_md
                .contains("ZERO tool calls after `delegate_task`")
        );
    }
}
