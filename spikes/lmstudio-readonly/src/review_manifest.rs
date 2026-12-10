//! Offline review manifest. This module has no transport or execution entry point.
use crate::{
    UniqueValue,
    profile::{self, LoadSupplement, ValidatedProfile},
};
use serde_json::{Value, json};

#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;
#[derive(Debug)]
pub struct Manifest(Value);
const A: &[u8] = include_bytes!("../../../reference/lmstudio/qwen4-q6-512k.load.json");
const D: &[u8] = include_bytes!("../../../reference/lmstudio/qwen4-q6-64k.load.json");
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
            }
        })
        && s.as_bytes()[14] == b'4'
        && matches!(s.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
}
impl Manifest {
    pub fn generate(run: &str, model: &str) -> Result<Self, Invalid> {
        if !uuid(run)
            || model.is_empty()
            || model.len() > 256
            || !model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_-.@".contains(&b))
            || model
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
        {
            return Err(Invalid);
        }
        let profiles: Vec<Value> = [("architect",A),("developer",D)].into_iter().map(|(role,bytes)| {
            let p = ValidatedProfile::with_supplement(bytes, LoadSupplement::EightCpuThreads).map_err(|_| Invalid)?;
            Ok(json!({"role":role,"reference":if role=="architect" {"reference/lmstudio/qwen4-q6-512k.load.json"}else{"reference/lmstudio/qwen4-q6-64k.load.json"},"source_utf8":std::str::from_utf8(bytes).map_err(|_| Invalid)?,"native_40_fields":p.native(),"canonical_identity":profile::fingerprint(p.native()).map_err(|_| Invalid)?,"thread_supplement":{"key":"llm.load.llama.cpuThreadPoolSize","value":8,"authority":"docs/native-config-qualification.md; proposed request, engine honoring NOT RUN"},"temporary_identifier":format!("modelrelay-r02-{role}-{run}")}))
        }).collect::<Result<_,Invalid>>()?;
        Ok(Self(json!({
            "schema_version":1,"mode":"offline-review-only","run_uuid":run,"model_key":model,
            "backend":"ws://127.0.0.1:1234/llm","inference_backend":"http://127.0.0.1:1234/v1/chat/completions","proposed_proxy":"http://127.0.0.1:1237",
            "provenance":{"sdk_version":"2.1.0","sdk_mjs_sha256":"d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66","classification":"source-derived; recheck installed bytes before future execution"},
            "profiles":profiles,
            "request_settings":{"temperature":1,"top_k":20,"top_p":0.95,"min_p":0,"repeat_penalty":1,"presence_penalty":0,"frequency_penalty":0,"max_output_tokens":256,"reasoning_budget_tokens":128,"reasoning_budget_exhaustion_message":"[offline synthetic budget exhausted]","cpu_threads":8,"status":"proposed; API representability and engine honoring unresolved; explicit limits differ from saved defaults; no saved-default mutation"},
            "limits":{"operation_timeout_ms":10000,"request_timeout_ms":30000,"total_run_timeout_ms":180000,"max_response_bytes":1048576,"max_requests":7,"retry_count":0},
            "scenarios":["A nonstream synthetic literal","D raw SSE synthetic text/reasoning fragmentation","D synthetic multiple tool IDs then fixture-only tool-result follow-up; no tool execution","A raw SSE synthetic completion","queued cancellation before load","active HTTP disconnect; terminal blocked, last scenario only"],
            "sequence":["preflight: recheck full plan/source/SDK identities, consent, exact residency disposition, authority gates, port1237 absent then exclusive bind only in future executor","R02: load architect; verify sole exact returned reference and all40 fields; prove idle; unload exact owned target; verify empty","R02: load developer; verify sole exact returned reference and all40 fields; prove idle; unload exact owned target; verify empty","R03 startup: load architect; verify exact ownership/config/idle; A request","R03 transition1: prove idle; unload owned architect; verify empty; load developer; verify; D request","R03 reuse: verify same exact owned developer/config/idle; D request plus fixture tool follow-up","R03 transition2: prove idle; unload owned developer; verify empty; load architect; verify; A request","queued cancellation fixture; active disconnect last; ambiguity retains gate and blocks cleanup","normal cleanup only with proven idle: unload exact owned test resident; verify empty; close only owned proxy listener; restore separately authorized disposition"],
            "metrics":{"r02_qualification_loads":2,"r03_startup_loads":1,"r03_true_profile_transitions":2,"r03_same_profile_reloads":0,"status":"proposed expectations; aborts/qualification loads reported separately"},
            "authority":{"consent":"ungranted","resident_disposition":"unresolved; fresh exact local instance/model/identifier required; friendly ID never adopts","ownership_receipts":"none; only post-load exact config/reference verification can create mock receipt","generation":"unavailable; caller UUID is not backend epoch","exclusive_use":"operator assumption is not technical authority","idle":"snapshot idle/queued0 is not atomic quiescence","unload":"identifier-only TOCTOU unresolved"},
            "restore":{"policy":"unresolved; operator-cleared means empty; adoption requires separate exact-instance unload and complete reload authorization","snapshot":"ignored local only; no receipt or consent follows from file existence","limits":"reload loses original reference, active sessions, KV/checkpoint cache and time metadata; unsupported capture/apply blocks before original unload","uncertainty":"stop admission; retain blocked gate; leave external backend running; read-only inspect; manual recovery; never retry ambiguous request, force unload, unload-all or kill"},
            "status":{"manifest":"proposed","schema_preflight":"offline-passed after exact validation only","live":"live-not-run","load":"blocked","unload":"blocked","inference":"blocked","http_cancel":"blocked"},
            "missing_authority":["explicit run/profile/request/resident/recovery consent","fresh exact resident disposition and native config capture","supported backend generation and exclusive authority","atomic idle/drain and exact-instance unload safety","HTTP cancellation correlation/completion barrier","verified per-request settings representation and effective behavior","reviewed live transport/proxy executor (absent)"],
            "mock_command":"cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target mock_lifecycle -- --test-threads=1"
        })))
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, Invalid> {
        if bytes.len() > crate::MAX_MESSAGE_BYTES {
            return Err(Invalid);
        }
        let UniqueValue(v) = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
        let expected = Self::generate(
            v["run_uuid"].as_str().ok_or(Invalid)?,
            v["model_key"].as_str().ok_or(Invalid)?,
        )?;
        if expected.0 != v {
            return Err(Invalid);
        }
        Ok(expected)
    }
    pub fn validate_expected(bytes: &[u8], run: &str, model: &str) -> Result<Self, Invalid> {
        let parsed = Self::parse(bytes)?;
        if parsed.0 != Self::generate(run, model)?.0 {
            return Err(Invalid);
        }
        Ok(parsed)
    }
    pub fn json(&self) -> &Value {
        &self.0
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const RUN: &str = "12345678-1234-4234-8234-123456789abc";
    #[test]
    fn deterministic_and_complete() {
        let a = Manifest::generate(RUN, "synthetic/model").unwrap();
        assert_eq!(
            a.json(),
            Manifest::generate(RUN, "synthetic/model").unwrap().json()
        );
        Manifest::parse(&serde_json::to_vec(a.json()).unwrap()).unwrap();
        for p in a.json()["profiles"].as_array().unwrap() {
            assert_eq!(
                p["native_40_fields"]["fields"].as_array().unwrap().len(),
                40
            );
        }
    }
    #[test]
    fn tampering_and_authority_fail_closed() {
        for (key, value) in [
            ("schema_version", json!(2)),
            ("backend", json!("ws://remote:1234/llm")),
            ("extra", json!(true)),
            ("authority", json!({"consent":"granted"})),
            ("profiles", json!([])),
            ("request_settings", json!({"unsupported":true})),
            ("run_uuid", json!("bad")),
            ("model_key", json!("../escape")),
        ] {
            let mut p = Manifest::generate(RUN, "synthetic/model").unwrap().0;
            p[key] = value;
            assert!(
                Manifest::parse(&serde_json::to_vec(&p).unwrap()).is_err(),
                "{key}"
            );
        }
        assert!(Manifest::parse(br#"{"run_uuid":"a","run_uuid":"b"}"#).is_err());
        assert!(Manifest::parse(b"{").is_err());
    }
    #[test]
    fn nested_changes_rejected() {
        for (pointer, value) in [
            (
                "/profiles/0/native_40_fields/fields/0/value",
                json!("wrong"),
            ),
            ("/profiles/0/canonical_identity", json!("wrong")),
            ("/profiles/0/role", json!("developer")),
            ("/profiles/0/reference", json!("../escape")),
            ("/profiles/0/thread_supplement/value", json!(4)),
            ("/request_settings/cpu_threads", json!(4)),
            ("/request_settings/max_output_tokens", json!(999)),
            ("/sequence/4", json!("skip ownership and unload")),
            ("/metrics/r03_true_profile_transitions", json!(0)),
        ] {
            let mut p = Manifest::generate(RUN, "synthetic/model").unwrap().0;
            *p.pointer_mut(pointer).unwrap() = value;
            assert!(
                Manifest::parse(&serde_json::to_vec(&p).unwrap()).is_err(),
                "{pointer}"
            );
        }
    }
    #[test]
    fn expected_run_and_model_are_independently_bound() {
        let model = "qwen4-35b-a3b@q6_k_xl";
        let bytes = serde_json::to_vec(Manifest::generate(RUN, model).unwrap().json()).unwrap();
        Manifest::validate_expected(&bytes, RUN, model).unwrap();
        assert!(
            Manifest::validate_expected(&bytes, "12345678-1234-4234-8234-123456789abd", model)
                .is_err()
        );
        assert!(Manifest::validate_expected(&bytes, RUN, "synthetic/alternate").is_err());
        Manifest::parse(&bytes).unwrap();
    }
}
