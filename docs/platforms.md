# OpenCode & T3 Code Platform Integration

ModelRelay preserves native OpenCode and T3 Code behavior—it never implements a second agent runtime, host-side orchestration engine, or private T3 session API.

## OpenCode (Agentic Platform)

- **Provider fragment:** [`integrations/opencode/provider-fragment.json`](../integrations/opencode/provider-fragment.json) defines the `modelrelay` OpenAI-compatible provider targeting `http://127.0.0.1:1236/v1` with two public routes:
  - `modelrelay/architect` (`524,288` context, `32,768` output cap, `reasoning_effort: "high"`, text + image input, tools enabled)
  - `modelrelay/developer` (`131,072` context, `32,768` output cap, `reasoning_effort: "high"`, text + image input, tools enabled)
- **Compatibility:** Uses `aisdk:@ai-sdk/openai-compatible` with `reasoningField: "reasoning_content"`. Provider edits require explicit user consent and never overwrite unrelated providers or project overrides.
- **Multimodal input:** Image input (`["text", "image"]`) is declared per model route only for reviewed multimodal presets; base64 image payloads count toward the relay's 8 MiB serialized request cap.
- **Offline verification:** Run `./tools/test.ps1 -OpenCode` (requires the pinned local OpenCode 2.5.1 binary; runs in a completely isolated temporary home against a synthetic loopback peer).

## T3 Code (Skill Platform)

- **Project-local skills:** Installed via `modelrelay skills install PROJECT` into `.opencode/skills/modelrelay-{architect,coordinator,developer}/SKILL.md` (see [`docs/skills-and-agent.md`](skills-and-agent.md)).
- **Native async delegation:** T3's `orchestrator_capabilities` + `delegate_task` (`mode: "async"`, `isolation: "shared"`) drive Architect → Coordinator → Developer handoffs. Dispatching agents execute zero tool calls after `delegate_task` in the same turn and wait for native background wake rather than polling or using 45-second blocking `mode: "wait"`.
- **Route mapping (`roles/routes.json`):**
  - Implementation: Architect → `modelrelay/architect`; Coordinator & Developer → `modelrelay/developer`.
  - Research-only: Research Architect & Research Coordinator → `modelrelay/architect` (serial, read-only, no Developer).
- **Verification boundary:** Native skill instructions guide workflow discipline but are not a security sandbox; native tool permissions, protected-file checks in `modelrelay-agent`, and independent Architect diff/test verification remain mandatory.

Historical M4 compatibility, restriction, and nested-delegation evidence is archived under [`docs/history/m1-m4/`](history/m1-m4/).
