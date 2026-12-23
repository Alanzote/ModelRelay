//! Shared cross-platform plugin protocol contracts, length-prefixed JSON stdio transport,
//! and typed plugin base traits (`ProviderPlugin`, `SkillBindingPlugin`, `ObserverPlugin`).
//!
//! Both `modelrelay-core` / `modelrelay-cli` and out-of-process plugins import these exact
//! types so wire envelopes, handshakes, and method payloads stay compile-time synchronized.
pub mod backend;
pub mod framing;
pub mod manifest;
pub mod provider;
pub mod skill_binding;

use serde::{Deserialize, Serialize};

/// Empty `{}` JSON object parameter for zero-argument RPC methods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmptyParams {}
