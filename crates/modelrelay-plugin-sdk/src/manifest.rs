//! Shared plugin manifest, pinning, and `hello` handshake contracts.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloParams {
    pub min: u32,
    pub max: u32,
}

impl HelloParams {
    pub const V1: Self = Self { min: 1, max: 1 };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelloReply {
    pub plugin: String,
    pub version: u32,
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    pub schema: u32,
    pub kind: String,
    pub executable: String,
    pub host: u32,
    pub min: u32,
    pub max: u32,
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinEntry {
    pub kind: String,
    pub manifest_sha256: String,
    pub executable_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinsFile {
    pub schema: u32,
    pub plugins: BTreeMap<String, PinEntry>,
}
