//! Shared declarative plugin settings schema contracts (`settings_schema` capability).
//! Content-free and credential-free: plugins declare typed form sections and fields so
//! `modelrelay-ui` can render validated editors without hardcoding vendor schemas.
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopServicePreset {
    pub status_args: Vec<String>,
    pub start_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop_args: Vec<String>,
}

/// Optional read-only auto-detection hints advertised by a backend plugin so the UI can
/// locate and SHA-256 hash a local desktop backend + probe CLI without hardcoding vendors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopAutoConfigSpec {
    pub image_candidates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_class: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probe_candidates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probe_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<DesktopServicePreset>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSchemaReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_endpoint: Option<SocketAddr>,
    #[serde(default)]
    pub supports_local_desktop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_preset: Option<DesktopAutoConfigSpec>,
    pub sections: Vec<SettingsSection>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsSection {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub fields: Vec<SettingField>,
}

/// Generic hardware-profile field mirrored into a backend-specific load setting.
/// When declared by a backend plugin, UI editors synchronize the bound backend field
/// from the top-level profile control and hide the duplicate entry unless advanced view is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileFieldBinding {
    Context,
    MaxParallel,
    UnifiedKvCache,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingField {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default)]
    pub advanced: bool,
    #[serde(default)]
    pub required: bool,
    pub kind: FieldKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<SettingValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binds_to: Option<ProfileFieldBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumOption {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldKind {
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_len: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
    },
    Integer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
    Float {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
    Boolean,
    Enum {
        options: Vec<EnumOption>,
    },
    SocketAddr {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_port: Option<u16>,
    },
    FilePath {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        filters: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SettingValue {
    String(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}
