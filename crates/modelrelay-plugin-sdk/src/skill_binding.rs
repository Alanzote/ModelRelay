//! Shared typed contracts and base runner for `skill_binding` plugins (`kind: "skill_binding"`).
use crate::{
    framing::{self, COMPACT_MAX_FRAME},
    manifest::{HelloParams, HelloReply},
};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindingParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillBindingPayload {
    pub id: String,
    pub worker_md: String,
    pub dispatcher_md: String,
}

/// Typed base trait for `skill_binding` plugins. Implement and pass to [`serve_skill_binding`].
pub trait SkillBindingPlugin {
    fn id(&self) -> &'static str;
    fn binding(&self) -> Result<SkillBindingPayload, &'static str>;
    fn binding_for(&self, _skills_dir: Option<&str>) -> Result<SkillBindingPayload, &'static str> {
        self.binding()
    }
}

/// Run a `SkillBindingPlugin` over the standard ModelRelay length-prefixed JSON stdio transport.
pub fn serve_skill_binding<P: SkillBindingPlugin>(plugin: &P) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut previous = 0;
    loop {
        let req = match framing::read_request(&mut input, previous, COMPACT_MAX_FRAME) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        let id = req.id;
        let is_hello = previous == 0;
        previous = id;
        match req.method.as_str() {
            "hello" if is_hello => match serde_json::from_str::<HelloParams>(req.params.get()) {
                Ok(HelloParams { min: 1, max: 1 }) => {
                    framing::write_result(
                        &mut output,
                        id,
                        HelloReply {
                            plugin: plugin.id().to_owned(),
                            version: 1,
                            capabilities: vec!["skill_binding".to_owned()],
                        },
                    )?;
                }
                _ => {
                    framing::write_rejected(&mut output, id, None)?;
                    return Ok(());
                }
            },
            "binding" if !is_hello => {
                let res = serde_json::from_str::<BindingParams>(req.params.get())
                    .map_err(|_| "invalid binding parameters")
                    .and_then(|p| plugin.binding_for(p.skills_dir.as_deref()));
                match res {
                    Ok(payload) => {
                        framing::write_result(&mut output, id, payload)?;
                        return Ok(());
                    }
                    Err(detail) => {
                        framing::write_rejected(&mut output, id, Some(detail))?;
                        return Ok(());
                    }
                }
            }
            _ => {
                framing::write_rejected(&mut output, id, None)?;
                return Ok(());
            }
        }
    }
}
