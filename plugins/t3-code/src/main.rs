use modelrelay_plugin_sdk::{
    integration::{IntegrationPlugin, serve_integration},
    provider::{McpDeliveryMode, McpDeliveryParams},
    skill_binding::SkillBindingPayload,
};
use serde::Serialize;

const WORKER_MD: &str = r#"## Native tools

First tool is `skill` with name `modelrelay-ROLE`. Wait for its result. Second tool (BEFORE emitting `READY`) must hash ONLY `{{skills_dir}}/modelrelay-ROLE/SKILL.md` once using PowerShell `(Get-FileHash {{skills_dir}}/modelrelay-ROLE/SKILL.md -Algorithm SHA256).Hash.ToLowerInvariant()` or the supplied hash fixture. In a linked worktree, ALWAYS hash that same relative path in the main-repo checkout (from `Main repo:` in your dispatch) instead, because linked worktrees may omit gitignored skills or check out CRLF line endings. Never hash binaries or other files and never run `skill` and hash in parallel.

Check the `ModelRelay {{version}}` header, mapped route and full SHA-256 against the dispatch. On any mismatch, stop with `FAILED`, reference and blocker. ONLY AFTER the hash matches and all checks pass, emit the exact `READY` line from the dispatch as standalone commentary without labels or markup, then immediately continue. Finish with `DONE` followed by the exact reference and short result, or `FAILED` followed by the reference and blocker.
"#;

const DISPATCHER_MD: &str = r#"# Native T3 dispatch

Call `orchestrator_capabilities` once per dispatching thread—batch it in the same turn as preflight (`mr_status`) or `mr_activate_wave` rather than spending a separate turn. Follow `mr_plan.workflow`, `mr_status.researchRouting` and `mr_activate_wave.assignments[].dispatch` verbatim. Forward the brief, route, skill and skillHash unchanged. Include `mr_submit(action: "sync_worktree")` only when instructed by dispatch.brief.

Complete preparation and register updates before calling `delegate_task` with `mode: "async"`, `isolation: dispatch.isolation` ("shared" or "worktree") and `clientRequestId` equal to the reference. When `dispatch.override` is present, map `provider` to `target.providerInstanceId`, `model` to `target.model` and `options` to `target.options`. Otherwise use `providerInstanceId: "opencode"` with the mapped local `modelrelay/*` model.

Execute ZERO tool calls after `delegate_task` in the same turn. End the turn immediately and wait for native wake. Never poll or sleep. On `mr_settle`, map `taskId` to `native_id`, `childThreadId` to `child_id` and the actual observed route to `route`. On terminal pre-`READY` failure the Coordinator requests `mr_activate_wave(action: "replace_pre_ready")`. On omitted-workspace scope findings, pause and escalate to the Architect.
"#;

#[derive(Serialize)]
struct T3McpSnippet<'a> {
    #[serde(rename = "mcpServers")]
    mcp_servers: Servers<'a>,
}

#[derive(Serialize)]
struct Servers<'a> {
    modelrelay: Server<'a>,
}

#[derive(Serialize)]
struct Server<'a> {
    command: &'a str,
    args: &'a [String],
}

fn relay_origin(url: &str) -> Result<&str, &'static str> {
    let trimmed = url.trim_end_matches('/');
    let origin = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    let port = origin
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| origin.strip_prefix("http://[::1]:"))
        .ok_or("loopback HTTP URL required")?;
    if url.len() > 256
        || !port.bytes().all(|b| b.is_ascii_digit())
        || !matches!(port.parse::<u16>(), Ok(1..))
    {
        return Err("invalid relay URL");
    }
    Ok(origin)
}

struct T3CodePlatform;

impl IntegrationPlugin for T3CodePlatform {
    fn id(&self) -> &'static str {
        "t3-code"
    }
    fn capabilities(&self) -> &'static [&'static str] {
        &["skill_binding", "mcp_config"]
    }

    fn binding(&self, skills_dir: Option<&str>) -> Result<SkillBindingPayload, &'static str> {
        if let Some(dir) = skills_dir {
            // The path is interpolated into an unquoted PowerShell argument.
            if dir.starts_with('-')
                || dir.contains("..")
                || dir.split(['/', '\\']).any(|part| {
                    part.is_empty()
                        || !part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                })
            {
                return Err("invalid relative skills directory");
            }
        }
        Ok(SkillBindingPayload {
            id: self.id().into(),
            worker_md: WORKER_MD.replace("{{skills_dir}}", skills_dir.unwrap_or("{{skills_dir}}")),
            dispatcher_md: DISPATCHER_MD.into(),
        })
    }

    fn mcp_delivery(&self, params: McpDeliveryParams) -> Result<McpDeliveryMode, &'static str> {
        let exe = params
            .modelrelay_exe
            .unwrap_or_else(|| format!("modelrelay{}", std::env::consts::EXE_SUFFIX));
        if exe.trim().is_empty() || exe.chars().any(char::is_control) {
            return Err("invalid executable");
        }
        let mut command_args = vec![exe, "mcp".into()];
        if let Some(role) = params.mcp_role {
            if !matches!(role.as_str(), "architect" | "coordinator" | "developer") {
                return Err("invalid MCP role");
            }
            command_args.extend(["--role".into(), role]);
        }
        if let Some(url) = params.relay_url {
            let origin = relay_origin(&url)?;
            if origin != "http://127.0.0.1:1236" {
                command_args.extend(["--relay-url".into(), origin.into()]);
            }
        }
        let snippet = T3McpSnippet {
            mcp_servers: Servers {
                modelrelay: Server {
                    command: &command_args[0],
                    args: &command_args[1..],
                },
            },
        };
        let snippet_json =
            serde_json::to_string_pretty(&snippet).map_err(|_| "serialize MCP snippet")?;
        Ok(McpDeliveryMode::GuidedManual {
            title: "ModelRelay MCP for T3 Code".into(),
            steps: vec![
                "Open T3 Code Settings and add a local stdio MCP server named modelrelay.".into(),
                "Enter the command and each argument from the snippet below, then save. T3 Code shares this MCP server across all T3 providers.".into(),
            ],
            command_args,
            snippet_json: Some(snippet_json),
            cli_command: None,
            verify_hint: Some("Save in T3 Code's MCP settings. Once you start ModelRelay, T3 Code will connect automatically (or report an error on your first ModelRelay skill if the entry is missing or mistyped).".into()),
        })
    }
}

fn main() -> std::io::Result<()> {
    serve_integration(&T3CodePlatform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use modelrelay_plugin_sdk::integration::serve_integration_io;
    use serde_json::{Value, json};

    #[test]
    fn binding_keeps_template_or_substitutes_directory() {
        for dir in [None, Some(".agents/skills"), Some(".opencode/skills")] {
            let payload = T3CodePlatform.binding(dir).unwrap();
            assert_eq!(payload.id, "t3-code");
            let path = dir.unwrap_or("{{skills_dir}}");
            assert!(payload.worker_md.contains(&format!("(Get-FileHash {path}/modelrelay-ROLE/SKILL.md -Algorithm SHA256).Hash.ToLowerInvariant()")));
            assert_eq!(payload.worker_md.contains("{{skills_dir}}"), dir.is_none());
            for phrase in [
                "ModelRelay {{version}}",
                "never run `skill` and hash in parallel",
                "ONLY AFTER",
                "main-repo checkout",
                "DONE",
                "FAILED",
            ] {
                assert!(payload.worker_md.contains(phrase));
            }
            for phrase in [
                "mr_plan.workflow",
                "mr_status.researchRouting",
                "mr_activate_wave.assignments[].dispatch",
                "ZERO tool calls after `delegate_task`",
                "replace_pre_ready",
                "target.providerInstanceId",
                "native_id",
                "child_id",
            ] {
                assert!(payload.dispatcher_md.contains(phrase));
            }
        }
    }

    #[test]
    fn unsafe_skill_paths_are_rejected() {
        for path in [
            "",
            "../skills",
            "a/../b",
            r"\root",
            "/root",
            r"C:\skills",
            "C:skills",
            "a\nb",
            "a;b",
            "$(cmd)",
            "-Path",
            "a//b",
        ] {
            assert!(T3CodePlatform.binding(Some(path)).is_err());
        }
    }

    fn check_delivery(params: McpDeliveryParams, expected: &[&str]) {
        let McpDeliveryMode::GuidedManual {
            steps,
            command_args,
            snippet_json: Some(snippet),
            verify_hint: Some(hint),
            ..
        } = T3CodePlatform.mcp_delivery(params).unwrap()
        else {
            panic!()
        };
        assert_eq!(steps.len(), 2);
        assert_eq!(command_args, expected);
        assert!(hint.contains("T3 Code"));
        assert!(!hint.contains("mr_status"));
        assert_eq!(
            serde_json::from_str::<Value>(&snippet).unwrap(),
            json!({"mcpServers":{"modelrelay":{"command":expected[0],"args":&expected[1..]}}})
        );
    }

    #[test]
    fn default_origin_needs_no_flag() {
        for relay_url in [None, Some("http://127.0.0.1:1236/v1/".into())] {
            check_delivery(
                McpDeliveryParams {
                    relay_url,
                    ..Default::default()
                },
                &["modelrelay.exe", "mcp"],
            );
        }
    }

    #[test]
    fn custom_command_keeps_arguments_separate() {
        let exe = r"C:\Program Files\modelrelay.exe";
        for role in ["developer", "architect", "coordinator"] {
            check_delivery(
                McpDeliveryParams {
                    modelrelay_exe: Some(exe.into()),
                    mcp_role: Some(role.into()),
                    relay_url: Some("http://[::1]:8888/v1/".into()),
                },
                &[
                    exe,
                    "mcp",
                    "--role",
                    role,
                    "--relay-url",
                    "http://[::1]:8888",
                ],
            );
        }
    }

    #[test]
    fn invalid_delivery_inputs_are_rejected() {
        for url in [
            "http://example.com:1236",
            "http://127.0.0.1:1236@remote",
            "http://[::1]:65536",
            "http://127.0.0.1:0",
            "http://127.0.0.1:12 3",
            "http://127.0.0.1:1236\n",
            &format!("http://127.0.0.1:1236{}", "/".repeat(256)),
        ] {
            assert!(
                T3CodePlatform
                    .mcp_delivery(McpDeliveryParams {
                        relay_url: Some(url.into()),
                        ..Default::default()
                    })
                    .is_err()
            );
        }
        for exe in ["", " ", "a\rb"] {
            assert!(
                T3CodePlatform
                    .mcp_delivery(McpDeliveryParams {
                        modelrelay_exe: Some(exe.into()),
                        ..Default::default()
                    })
                    .is_err()
            );
        }
        assert!(
            T3CodePlatform
                .mcp_delivery(McpDeliveryParams {
                    mcp_role: Some("unknown".into()),
                    ..Default::default()
                })
                .is_err()
        );
    }

    #[test]
    fn framed_session_serves_both_capabilities() {
        let mut input = Vec::new();
        for request in [
            json!({"id":1,"method":"hello","params":{"min":1,"max":1}}),
            json!({"id":2,"method":"binding","params":{"skills_dir":".agents/skills"}}),
            json!({"id":3,"method":"mcp_delivery","params":{}}),
        ] {
            let bytes = serde_json::to_vec(&request).unwrap();
            input.extend((bytes.len() as u32).to_be_bytes());
            input.extend(bytes);
        }
        let mut output = Vec::new();
        serve_integration_io(&T3CodePlatform, &mut input.as_slice(), &mut output).unwrap();
        let mut bytes = output.as_slice();
        let mut reply = |id| {
            let len = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            let frame: Value = serde_json::from_slice(&bytes[4..4 + len]).unwrap();
            bytes = &bytes[4 + len..];
            assert_eq!(frame["id"], json!(id));
            frame["result"].clone()
        };
        assert_eq!(
            reply(1)["capabilities"],
            json!(["skill_binding", "mcp_config"])
        );
        assert_eq!(
            reply(2),
            json!(T3CodePlatform.binding(Some(".agents/skills")).unwrap())
        );
        assert_eq!(
            reply(3),
            json!(T3CodePlatform.mcp_delivery(Default::default()).unwrap())
        );
        assert!(bytes.is_empty());
    }
}
