//! Declarative plugin settings form renderer & validator driven solely by
//! `modelrelay_plugin_sdk::settings::SettingsSchemaReply` (zero vendor hardcoding).
//!
//! Reads and mutates arbitrary plugin-defined dot-separated keys inside a JSON object
//! (`serde_json::Map<String, Value>`) and supports a validated raw-JSON fallback toggle.
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use modelrelay_plugin_sdk::settings::{
    FieldKind, ProfileFieldBinding, SettingField, SettingValue, SettingsSchemaReply,
};
use serde_json::{Map, Value};
use std::net::SocketAddr;

/// Read a key from either a `<section_id>.fields` key/value array (unwrapping
/// `{ "checked": bool, "value": inner }` objects) or a nested dot-separated path.
pub fn get_section_field_value<'a>(
    root: &'a Map<String, Value>,
    section_id: &str,
    field_key: &str,
) -> Option<&'a Value> {
    if let Some(fields) = root
        .get(section_id)
        .and_then(Value::as_object)
        .and_then(|sec| sec.get("fields"))
        .and_then(Value::as_array)
    {
        for entry in fields {
            if entry.get("key").and_then(Value::as_str) == Some(field_key) {
                let raw = entry.get("value")?;
                return Some(unwrap_checked_value(raw));
            }
        }
        return None;
    }
    get_dot_value(root, field_key)
}

/// Write a key into either an existing `<section_id>.fields` key/value array
/// (preserving `{ "checked": true, "value": ... }` wrappers when present) or a
/// nested dot-separated path.
pub fn set_section_field_value(
    root: &mut Map<String, Value>,
    section_id: &str,
    field_key: &str,
    value: Value,
) {
    if let Some(fields) = root
        .get_mut(section_id)
        .and_then(Value::as_object_mut)
        .and_then(|sec| sec.get_mut("fields"))
        .and_then(Value::as_array_mut)
    {
        for entry in fields.iter_mut() {
            if entry.get("key").and_then(Value::as_str) == Some(field_key)
                && let Some(obj) = entry.as_object_mut()
            {
                if let Some(slot) = obj.get_mut("value")
                    && is_checked_wrapper(slot)
                    && let Some(wrapper) = slot.as_object_mut()
                {
                    wrapper.insert("checked".to_owned(), Value::Bool(true));
                    wrapper.insert("value".to_owned(), value);
                } else {
                    obj.insert("value".to_owned(), value);
                }
                return;
            }
        }
        let mut entry = Map::new();
        entry.insert("key".to_owned(), Value::String(field_key.to_owned()));
        entry.insert("value".to_owned(), value);
        fields.push(Value::Object(entry));
        return;
    }
    set_dot_value(root, field_key, value);
}

/// Remove a key from either a `<section_id>.fields` key/value array or a dot path.
pub fn remove_section_field_value(
    root: &mut Map<String, Value>,
    section_id: &str,
    field_key: &str,
) {
    if let Some(fields) = root
        .get_mut(section_id)
        .and_then(Value::as_object_mut)
        .and_then(|sec| sec.get_mut("fields"))
        .and_then(Value::as_array_mut)
    {
        fields.retain(|entry| entry.get("key").and_then(Value::as_str) != Some(field_key));
        return;
    }
    remove_dot_value(root, field_key);
}

fn is_checked_wrapper(val: &Value) -> bool {
    val.as_object().is_some_and(|obj| {
        obj.len() == 2
            && obj.get("checked").is_some_and(Value::is_boolean)
            && obj.contains_key("value")
    })
}

fn unwrap_checked_value(val: &Value) -> &Value {
    if is_checked_wrapper(val)
        && let Some(inner) = val.as_object().and_then(|obj| obj.get("value"))
    {
        return inner;
    }
    val
}

/// Read a dot-separated key (e.g. `a.b.c`) from a JSON object.
pub fn get_dot_value<'a>(root: &'a Map<String, Value>, dotted_key: &str) -> Option<&'a Value> {
    let mut parts = dotted_key.split('.').peekable();
    let mut current_map = root;
    while let Some(seg) = parts.next() {
        let val = current_map.get(seg)?;
        if parts.peek().is_none() {
            return Some(val);
        }
        current_map = val.as_object()?;
    }
    None
}

/// Set a dot-separated key inside a JSON object, creating intermediate objects as needed.
pub fn set_dot_value(root: &mut Map<String, Value>, dotted_key: &str, value: Value) {
    let parts: Vec<&str> = dotted_key.split('.').collect();
    if parts.is_empty() {
        return;
    }
    let mut current = root;
    for seg in &parts[..parts.len() - 1] {
        let entry = current
            .entry((*seg).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        current = entry.as_object_mut().expect("object inserted above");
    }
    if let Some(last) = parts.last() {
        current.insert((*last).to_owned(), value);
    }
}

/// Remove a dot-separated key from a JSON object (used when clearing optional empty fields).
pub fn remove_dot_value(root: &mut Map<String, Value>, dotted_key: &str) {
    let parts: Vec<&str> = dotted_key.split('.').collect();
    if parts.is_empty() {
        return;
    }
    let mut current = root;
    for seg in &parts[..parts.len() - 1] {
        let Some(Value::Object(next)) = current.get_mut(*seg) else {
            return;
        };
        current = next;
    }
    if let Some(last) = parts.last() {
        current.remove(*last);
    }
}

fn default_json(val: &SettingValue) -> Value {
    match val {
        SettingValue::String(s) => Value::String(s.clone()),
        SettingValue::Int(n) => Value::Number((*n).into()),
        SettingValue::Float(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        SettingValue::Bool(b) => Value::Bool(*b),
    }
}

/// Validate all fields declared in `schema` against the current JSON object, returning
/// human-readable validation errors (empty vec when valid).
pub fn validate_schema_object(
    schema: &SettingsSchemaReply,
    root: &Map<String, Value>,
) -> Vec<String> {
    let mut errors = Vec::new();
    for section in &schema.sections {
        for field in &section.fields {
            let val = get_section_field_value(root, &section.id, &field.key);
            if val.is_none() {
                if field.required {
                    errors.push(format!("{}: required field is missing", field.label));
                }
                continue;
            }
            let val = val.expect("checked above");
            match &field.kind {
                FieldKind::Text { max_len, .. } => match val.as_str() {
                    Some(s) => {
                        if field.required && s.trim().is_empty() {
                            errors.push(format!("{}: must not be empty", field.label));
                        }
                        if let Some(max) = max_len
                            && s.len() > *max
                        {
                            errors.push(format!("{}: exceeds max length {max}", field.label));
                        }
                    }
                    None => errors.push(format!("{}: expected text", field.label)),
                },
                FieldKind::Integer { min, max, .. } => match val.as_i64() {
                    Some(n) => {
                        if let Some(lo) = min
                            && n < *lo
                        {
                            errors.push(format!("{}: must be >= {lo}", field.label));
                        }
                        if let Some(hi) = max
                            && n > *hi
                        {
                            errors.push(format!("{}: must be <= {hi}", field.label));
                        }
                    }
                    None => errors.push(format!("{}: expected integer", field.label)),
                },
                FieldKind::Float { min, max, .. } => match val.as_f64() {
                    Some(f) if f.is_finite() => {
                        if let Some(lo) = min
                            && f < *lo
                        {
                            errors.push(format!("{}: must be >= {lo}", field.label));
                        }
                        if let Some(hi) = max
                            && f > *hi
                        {
                            errors.push(format!("{}: must be <= {hi}", field.label));
                        }
                    }
                    _ => errors.push(format!("{}: expected finite number", field.label)),
                },
                FieldKind::Boolean => {
                    if !val.is_boolean() {
                        errors.push(format!("{}: expected boolean", field.label));
                    }
                }
                FieldKind::Enum { options } => match val.as_str() {
                    Some(s) if options.iter().any(|o| o.value == s) => {}
                    _ => errors.push(format!(
                        "{}: must be one of the declared options",
                        field.label
                    )),
                },
                FieldKind::SocketAddr { .. } => match val.as_str() {
                    Some(s) if s.parse::<SocketAddr>().is_ok() => {}
                    _ => errors.push(format!("{}: expected IP:port SocketAddr", field.label)),
                },
                FieldKind::FilePath { .. } => match val.as_str() {
                    Some(s) if !field.required || !s.trim().is_empty() => {}
                    _ => errors.push(format!("{}: expected file path string", field.label)),
                },
            }
        }
    }
    errors
}

/// Synchronize any backend fields declared with `binds_to` from the top-level profile values.
/// Returns `true` if `root` was modified.
///
/// When `max_parallel > 1`, `UnifiedKvCache` is always set to `true`. When `max_parallel == 1`,
/// an existing `true` backend value is preserved rather than clobbered to `false`.
pub fn sync_bound_profile_fields(
    schema: &SettingsSchemaReply,
    root: &mut Map<String, Value>,
    context: u32,
    max_parallel: u32,
    unified_kv_cache: bool,
) -> bool {
    let mut changed = false;
    let slots = max_parallel.max(1);
    for section in &schema.sections {
        for field in &section.fields {
            let Some(binding) = field.binds_to else {
                continue;
            };
            let desired = match binding {
                ProfileFieldBinding::Context => Value::Number(i64::from(context).into()),
                ProfileFieldBinding::MaxParallel => Value::Number(i64::from(slots).into()),
                ProfileFieldBinding::UnifiedKvCache => {
                    let existing_true = get_section_field_value(root, &section.id, &field.key)
                        .and_then(Value::as_bool)
                        == Some(true);
                    Value::Bool(slots > 1 || unified_kv_cache || existing_true)
                }
            };
            if get_section_field_value(root, &section.id, &field.key) != Some(&desired) {
                set_section_field_value(root, &section.id, &field.key, desired);
                changed = true;
            }
        }
    }
    changed
}

/// Returns `true` if the schema binds any backend field to `binding`.
pub fn schema_has_binding(schema: &SettingsSchemaReply, binding: ProfileFieldBinding) -> bool {
    schema
        .sections
        .iter()
        .any(|s| s.fields.iter().any(|f| f.binds_to == Some(binding)))
}

/// Render a declarative `SettingsSchemaReply` editor mutating `root` in-place.
/// Fields with `binds_to` are hidden unless `show_advanced` is enabled (and shown read-only
/// when visible, because they are synchronized from top-level profile fields).
/// Returns `true` if any field was modified.
pub fn render_schema_form(
    ui: &mut Ui,
    id_salt: &str,
    schema: &SettingsSchemaReply,
    root: &mut Map<String, Value>,
    show_advanced: bool,
    border: egui::Color32,
    muted: egui::Color32,
) -> bool {
    let mut changed = false;
    for section in &schema.sections {
        let visible_fields: Vec<&SettingField> = section
            .fields
            .iter()
            .filter(|f| show_advanced || (!f.advanced && f.binds_to.is_none()))
            .collect();
        if visible_fields.is_empty() {
            continue;
        }
        Frame::new()
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let avail = ui.available_width();
                ui.set_width(avail);
                ui.label(RichText::new(&section.title).strong().size(13.0));
                if let Some(ref desc) = section.description {
                    ui.label(RichText::new(desc).color(muted).size(11.5));
                }
                ui.add_space(8.0);
                let col_count = if avail >= 740.0 {
                    3
                } else if avail >= 440.0 {
                    2
                } else {
                    1
                };
                for (row_idx, chunk) in visible_fields.chunks(col_count).enumerate() {
                    if row_idx > 0 {
                        ui.add_space(10.0);
                    }
                    ui.columns(col_count, |cols| {
                        for (col_idx, field) in chunk.iter().enumerate() {
                            cols[col_idx].vertical(|ui| {
                                if render_field(ui, id_salt, &section.id, field, root, muted) {
                                    changed = true;
                                }
                            });
                        }
                    });
                }
            });
        ui.add_space(8.0);
    }
    changed
}

fn render_field(
    ui: &mut Ui,
    id_salt: &str,
    section_id: &str,
    field: &SettingField,
    root: &mut Map<String, Value>,
    muted: egui::Color32,
) -> bool {
    let mut changed = false;
    let existing = get_section_field_value(root, section_id, &field.key).cloned();
    let fallback = field.default_value.as_ref().map(default_json);
    let current = existing.as_ref().or(fallback.as_ref());

    let bound = field.binds_to.is_some();
    ui.horizontal(|ui| {
        ui.label(RichText::new(&field.label).strong().size(12.0));
        if field.required && !bound {
            ui.label(RichText::new("*").color(egui::Color32::from_rgb(230, 120, 80)));
        }
        if bound {
            ui.label(
                RichText::new("(synced from profile)")
                    .color(muted)
                    .size(10.5),
            );
        }
    });
    ui.add_space(2.0);

    let ctrl_w = ui.available_width().max(80.0);
    ui.add_enabled_ui(!bound, |ui| match &field.kind {
        FieldKind::Boolean => {
            let mut val = current.and_then(Value::as_bool).unwrap_or(false);
            ui.allocate_ui_with_layout(
                egui::vec2(ctrl_w, 26.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if ui.checkbox(&mut val, "Enabled").changed() {
                        set_section_field_value(root, section_id, &field.key, Value::Bool(val));
                        changed = true;
                    }
                },
            );
        }
        FieldKind::Integer {
            min,
            max,
            step,
            unit,
        } => {
            let lo = min.unwrap_or(i64::MIN / 2);
            let hi = max.unwrap_or(i64::MAX / 2);
            let mut val = current.and_then(Value::as_i64).unwrap_or(lo.max(0));
            let mut drag = egui::DragValue::new(&mut val).range(lo..=hi);
            if let Some(s) = step {
                drag = drag.speed((*s).max(1) as f64);
            }
            if let Some(u) = unit {
                drag = drag.suffix(format!(" {u}"));
            }
            if ui.add_sized([ctrl_w, 26.0], drag).changed() {
                set_section_field_value(root, section_id, &field.key, Value::Number(val.into()));
                changed = true;
            }
        }
        FieldKind::Float {
            min,
            max,
            step,
            unit,
        } => {
            let lo = min.unwrap_or(-1_000_000.0);
            let hi = max.unwrap_or(1_000_000.0);
            let mut val = current.and_then(Value::as_f64).unwrap_or(0.0);
            let mut drag = egui::DragValue::new(&mut val)
                .range(lo..=hi)
                .speed(step.unwrap_or(0.05));
            if let Some(s) = step
                && *s > 0.0
            {
                drag = drag.speed(*s);
            }
            if let Some(u) = unit {
                drag = drag.suffix(format!(" {u}"));
            }
            if ui.add_sized([ctrl_w, 26.0], drag).changed()
                && let Some(num) = serde_json::Number::from_f64(val)
            {
                set_section_field_value(root, section_id, &field.key, Value::Number(num));
                changed = true;
            }
        }
        FieldKind::Enum { options } => {
            let selected = current
                .and_then(Value::as_str)
                .unwrap_or_else(|| options.first().map_or("", |o| o.value.as_str()))
                .to_owned();
            let selected_label = options
                .iter()
                .find(|o| o.value == selected)
                .map_or(selected.as_str(), |o| o.label.as_str());
            let mut next = selected.clone();
            egui::ComboBox::from_id_salt(format!("{id_salt}_{}", field.key))
                .selected_text(selected_label)
                .width(ctrl_w)
                .show_ui(ui, |ui| {
                    for opt in options {
                        ui.selectable_value(&mut next, opt.value.clone(), &opt.label);
                    }
                });
            if next != selected {
                set_section_field_value(root, section_id, &field.key, Value::String(next));
                changed = true;
            }
        }
        FieldKind::Text {
            max_len,
            placeholder,
        } => {
            let mut text = current.and_then(Value::as_str).unwrap_or("").to_owned();
            let mut edit =
                egui::TextEdit::singleline(&mut text).vertical_align(egui::Align::Center);
            if let Some(ph) = placeholder {
                edit = edit.hint_text(ph);
            }
            if ui.add_sized([ctrl_w, 26.0], edit).changed() {
                if let Some(limit) = max_len
                    && text.len() > *limit
                {
                    text.truncate(*limit);
                }
                if text.is_empty() && !field.required {
                    remove_section_field_value(root, section_id, &field.key);
                } else {
                    set_section_field_value(root, section_id, &field.key, Value::String(text));
                }
                changed = true;
            }
        }
        FieldKind::SocketAddr { .. } | FieldKind::FilePath { .. } => {
            let mut text = current.and_then(Value::as_str).unwrap_or("").to_owned();
            if ui
                .add_sized(
                    [ctrl_w, 26.0],
                    egui::TextEdit::singleline(&mut text).vertical_align(egui::Align::Center),
                )
                .changed()
            {
                if text.is_empty() && !field.required {
                    remove_section_field_value(root, section_id, &field.key);
                } else {
                    set_section_field_value(root, section_id, &field.key, Value::String(text));
                }
                changed = true;
            }
        }
    });
    if let Some(ref help) = field.help {
        ui.add_space(2.0);
        ui.label(RichText::new(help).color(muted).size(11.0));
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use modelrelay_plugin_sdk::settings::{EnumOption, SettingsSection};

    #[test]
    fn dot_path_get_set_remove_and_validate_cover_all_field_kinds() {
        let schema = SettingsSchemaReply {
            default_endpoint: None,
            supports_local_desktop: false,
            desktop_preset: None,
            sections: vec![SettingsSection {
                id: "load".into(),
                title: "Load Parameters".into(),
                description: None,
                fields: vec![
                    SettingField {
                        key: "engine.load.offload".into(),
                        label: "Offload Layers".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Integer {
                            min: Some(0),
                            max: Some(64),
                            step: Some(1),
                            unit: None,
                        },
                        default_value: Some(SettingValue::Int(32)),
                        binds_to: None,
                    },
                    SettingField {
                        key: "engine.load.flash".into(),
                        label: "Flash".into(),
                        help: None,
                        advanced: false,
                        required: false,
                        kind: FieldKind::Boolean,
                        default_value: Some(SettingValue::Bool(true)),
                        binds_to: None,
                    },
                    SettingField {
                        key: "engine.mode".into(),
                        label: "Mode".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Enum {
                            options: vec![
                                EnumOption {
                                    value: "fast".into(),
                                    label: "Fast".into(),
                                },
                                EnumOption {
                                    value: "deep".into(),
                                    label: "Deep".into(),
                                },
                            ],
                        },
                        default_value: None,
                        binds_to: None,
                    },
                    SettingField {
                        key: "engine.endpoint".into(),
                        label: "Endpoint".into(),
                        help: None,
                        advanced: false,
                        required: false,
                        kind: FieldKind::SocketAddr {
                            default_port: Some(1234),
                        },
                        default_value: None,
                        binds_to: None,
                    },
                ],
            }],
        };

        let mut map = Map::new();
        // Missing required fields caught.
        let errs = validate_schema_object(&schema, &map);
        assert_eq!(errs.len(), 2);

        set_dot_value(&mut map, "engine.load.offload", Value::Number(128.into()));
        set_dot_value(&mut map, "engine.mode", Value::String("invalid".into()));
        set_dot_value(
            &mut map,
            "engine.endpoint",
            Value::String("not-addr".into()),
        );
        let errs2 = validate_schema_object(&schema, &map);
        assert_eq!(errs2.len(), 3);

        set_dot_value(&mut map, "engine.load.offload", Value::Number(32.into()));
        set_dot_value(&mut map, "engine.load.flash", Value::Bool(true));
        set_dot_value(&mut map, "engine.mode", Value::String("deep".into()));
        set_dot_value(
            &mut map,
            "engine.endpoint",
            Value::String("127.0.0.1:1234".into()),
        );
        assert!(validate_schema_object(&schema, &map).is_empty());
        assert_eq!(
            get_dot_value(&map, "engine.mode"),
            Some(&Value::String("deep".into()))
        );

        remove_dot_value(&mut map, "engine.endpoint");
        assert!(get_dot_value(&map, "engine.endpoint").is_none());
        assert!(validate_schema_object(&schema, &map).is_empty());
    }

    #[test]
    fn section_fields_array_and_checked_wrapper_round_trip_and_validate() {
        let schema = SettingsSchemaReply {
            default_endpoint: None,
            supports_local_desktop: false,
            desktop_preset: None,
            sections: vec![
                SettingsSection {
                    id: "load".into(),
                    title: "Load".into(),
                    description: None,
                    fields: vec![SettingField {
                        key: "engine.load.contextLength".into(),
                        label: "Context length".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Integer {
                            min: Some(1),
                            max: Some(524_288),
                            step: Some(1),
                            unit: None,
                        },
                        default_value: None,
                        binds_to: Some(ProfileFieldBinding::Context),
                    }],
                },
                SettingsSection {
                    id: "prediction".into(),
                    title: "Prediction".into(),
                    description: None,
                    fields: vec![SettingField {
                        key: "engine.prediction.topP".into(),
                        label: "Top P".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Float {
                            min: Some(0.0),
                            max: Some(1.0),
                            step: None,
                            unit: None,
                        },
                        default_value: None,
                        binds_to: None,
                    }],
                },
            ],
        };

        let mut root: Map<String, Value> = serde_json::from_str(
            r#"{
                "load": {
                    "fields": [
                        { "key": "engine.load.contextLength", "value": 131072 }
                    ]
                },
                "prediction": {
                    "fields": [
                        { "key": "engine.prediction.topP", "value": { "checked": true, "value": 0.95 } }
                    ]
                }
            }"#,
        )
        .unwrap();

        assert!(validate_schema_object(&schema, &root).is_empty());
        assert_eq!(
            get_section_field_value(&root, "load", "engine.load.contextLength")
                .and_then(Value::as_i64),
            Some(131_072)
        );
        assert_eq!(
            get_section_field_value(&root, "prediction", "engine.prediction.topP")
                .and_then(Value::as_f64),
            Some(0.95)
        );

        // Updating a checked-wrapper entry preserves the wrapper shape.
        set_section_field_value(
            &mut root,
            "prediction",
            "engine.prediction.topP",
            Value::Number(serde_json::Number::from_f64(0.85).unwrap()),
        );
        let raw_entry = &root["prediction"]["fields"][0]["value"];
        assert_eq!(raw_entry["checked"], Value::Bool(true));
        assert_eq!(raw_entry["value"].as_f64(), Some(0.85));
        assert!(validate_schema_object(&schema, &root).is_empty());
    }

    #[test]
    fn sync_bound_profile_fields_updates_context_parallel_and_preserves_single_slot_unified_kv() {
        let schema = SettingsSchemaReply {
            default_endpoint: None,
            supports_local_desktop: false,
            desktop_preset: None,
            sections: vec![SettingsSection {
                id: "load".into(),
                title: "Load".into(),
                description: None,
                fields: vec![
                    SettingField {
                        key: "engine.load.contextLength".into(),
                        label: "Context length".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Integer {
                            min: Some(1),
                            max: Some(524_288),
                            step: Some(1),
                            unit: None,
                        },
                        default_value: None,
                        binds_to: Some(ProfileFieldBinding::Context),
                    },
                    SettingField {
                        key: "engine.load.numParallelSessions".into(),
                        label: "Parallel sessions".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Integer {
                            min: Some(1),
                            max: Some(4),
                            step: Some(1),
                            unit: None,
                        },
                        default_value: None,
                        binds_to: Some(ProfileFieldBinding::MaxParallel),
                    },
                    SettingField {
                        key: "engine.load.useUnifiedKvCache".into(),
                        label: "Unified KV cache".into(),
                        help: None,
                        advanced: false,
                        required: true,
                        kind: FieldKind::Boolean,
                        default_value: None,
                        binds_to: Some(ProfileFieldBinding::UnifiedKvCache),
                    },
                ],
            }],
        };

        assert!(schema_has_binding(
            &schema,
            ProfileFieldBinding::UnifiedKvCache
        ));

        // Existing 1-slot profile with backend unified KV = true must not be clobbered to false.
        let mut root: Map<String, Value> = serde_json::from_str(
            r#"{
                "load": {
                    "fields": [
                        { "key": "engine.load.contextLength", "value": 524288 },
                        { "key": "engine.load.numParallelSessions", "value": 1 },
                        { "key": "engine.load.useUnifiedKvCache", "value": true }
                    ]
                }
            }"#,
        )
        .unwrap();

        assert!(sync_bound_profile_fields(
            &schema, &mut root, 393_216, 1, false
        ));
        assert_eq!(
            get_section_field_value(&root, "load", "engine.load.contextLength")
                .and_then(Value::as_i64),
            Some(393_216)
        );
        assert_eq!(
            get_section_field_value(&root, "load", "engine.load.useUnifiedKvCache")
                .and_then(Value::as_bool),
            Some(true)
        );

        // Enabling 2 parallel slots flips unified KV cache on automatically even when previously false.
        set_section_field_value(
            &mut root,
            "load",
            "engine.load.useUnifiedKvCache",
            Value::Bool(false),
        );
        assert!(sync_bound_profile_fields(
            &schema, &mut root, 196_608, 2, false
        ));
        assert_eq!(
            get_section_field_value(&root, "load", "engine.load.contextLength")
                .and_then(Value::as_i64),
            Some(196_608)
        );
        assert_eq!(
            get_section_field_value(&root, "load", "engine.load.numParallelSessions")
                .and_then(Value::as_i64),
            Some(2)
        );
        assert_eq!(
            get_section_field_value(&root, "load", "engine.load.useUnifiedKvCache")
                .and_then(Value::as_bool),
            Some(true)
        );
        // Second call with identical values is a no-op.
        assert!(!sync_bound_profile_fields(
            &schema, &mut root, 196_608, 2, true
        ));
    }
}
