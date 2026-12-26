//! Reads the questions a workflow asks when it is started by hand.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InputKind {
    Text,
    Number,
    Boolean,
    Choice,
    Environment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub name: String,
    pub description: String,
    pub required: bool,
    pub default: String,
    pub kind: InputKind,
    pub options: Vec<String>,
}

/// The inputs of a workflow that can be started by hand, in the file's order; None if it cannot.
pub fn dispatch_inputs(yaml: &str) -> Result<Option<Vec<Input>>, String> {
    // Without strict booleans the key `on` would be read as `true`.
    let options = serde_saphyr::options! { strict_booleans: true };
    let file: Value = serde_saphyr::from_str_with_options(yaml, options)
        .map_err(|e| {
            // The parser draws the file around the fault; one line is enough on screen.
            format!("The workflow file could not be read: {}", e.to_string().lines().next().unwrap_or_default())
        })?;
    let trigger = match &file["on"] {
        Value::String(name) if name == "workflow_dispatch" => &Value::Null,
        Value::Array(names) if names.iter().any(|n| n == "workflow_dispatch") => &Value::Null,
        Value::Object(map) => match map.get("workflow_dispatch") {
            Some(trigger) => trigger,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    let inputs = trigger["inputs"].as_object();
    Ok(Some(inputs.into_iter().flatten().map(|(name, spec)| input(name, spec)).collect()))
}

fn input(name: &str, spec: &Value) -> Input {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    Input {
        name: name.to_string(),
        description: text(&spec["description"]),
        required: spec["required"].as_bool().unwrap_or(false),
        default: text(&spec["default"]),
        kind: match spec["type"].as_str() {
            Some("number") => InputKind::Number,
            Some("boolean") => InputKind::Boolean,
            Some("choice") => InputKind::Choice,
            Some("environment") => InputKind::Environment,
            _ => InputKind::Text,
        },
        options: spec["options"].as_array().into_iter().flatten().map(text).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(yaml: &str) -> Vec<Input> {
        dispatch_inputs(yaml).unwrap().expect("can be started by hand")
    }

    #[test]
    fn on_as_a_word_list_or_map_is_accepted() {
        for yaml in ["on: workflow_dispatch", "on: [push, workflow_dispatch]", "on:\n  workflow_dispatch:\n  push:\n"] {
            assert_eq!(inputs(yaml), Vec::new(), "{yaml}");
        }
    }

    #[test]
    fn no_dispatch_trigger_is_none() {
        for yaml in ["on: push", "on: [push]", "on:\n  push:\n    branches: [main]\n", "name: x"] {
            assert_eq!(dispatch_inputs(yaml).unwrap(), None, "{yaml}");
        }
    }

    #[test]
    fn reads_every_input_type_in_file_order_with_defaults() {
        let got = inputs(
            "on:\n  workflow_dispatch:\n    inputs:\n      zeta:\n        description: Name it\n        required: true\n      count:\n        type: number\n        default: 3\n      dry:\n        type: boolean\n        default: true\n      size:\n        type: choice\n        options: [small, big]\n        default: big\n      env:\n        type: environment\n",
        );
        let summary: Vec<(&str, InputKind, &str, bool)> =
            got.iter().map(|i| (i.name.as_str(), i.kind, i.default.as_str(), i.required)).collect();
        assert_eq!(
            summary,
            [
                ("zeta", InputKind::Text, "", true),
                ("count", InputKind::Number, "3", false),
                ("dry", InputKind::Boolean, "true", false),
                ("size", InputKind::Choice, "big", false),
                ("env", InputKind::Environment, "", false),
            ]
        );
        assert_eq!((got[0].description.as_str(), got[3].options.clone()), ("Name it", vec!["small".to_string(), "big".to_string()]));
    }

    #[test]
    fn anchors_are_followed() {
        let got = inputs("x: &t\n  type: boolean\non:\n  workflow_dispatch:\n    inputs:\n      a: *t\n");
        assert_eq!(got[0].kind, InputKind::Boolean);
    }

    #[test]
    fn broken_yaml_says_it_cannot_be_read() {
        let error = dispatch_inputs("on: [push\n  : :").unwrap_err();
        assert!(error.starts_with("The workflow file could not be read"), "{error}");
    }

    #[test]
    fn an_unreadable_file_is_explained_in_one_line() {
        let reason = dispatch_inputs("on: [").unwrap_err();
        assert!(reason.contains("could not be read") && !reason.contains('\n'), "{reason}");
    }
}
