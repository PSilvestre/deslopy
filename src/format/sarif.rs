//! SARIF 2.1.0 diagnostic formatting, for CI and the tools that collect
//! static analysis results.

use std::fmt::Write as _;

use serde_json::{Value, json};

use super::Passed;
use crate::TOOL;
use crate::levels::{Level, Levels};
use crate::lint::{Diagnostic, Lint, Location, Picture};

const SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const VERSION: &str = "2.1.0";

pub(crate) fn render(diagnostics: &[Diagnostic], levels: &Levels, passed: &Passed) -> String {
    let mut rules: Vec<Value> =
        Lint::ALL.iter().map(|&lint| rule_descriptor(lint, levels)).collect();
    let mut results: Vec<Value> = diagnostics.iter().map(|d| result_json(d, levels)).collect();

    if let Some(debt) = passed.debt.as_ref().filter(|list| !list.fixed.is_empty()) {
        const FIXED: &str = "fixed-baseline-entry";
        rules.push(
            json!({"id": FIXED, "shortDescription": {"text": "A baseline entry is now fixed"}}),
        );
        results.extend(debt.fixed.iter().map(|entry| json!({
            "ruleId": FIXED,
            "level": "error",
            "message": {"text": format!("Remove fixed entry `{entry}` from {}.", debt.path)},
            "locations": [{"physicalLocation": {"artifactLocation": {"uri": artifact_uri(&debt.path)}}}]
        })));
    }
    let mut out = json!({
        "$schema": SCHEMA,
        "version": VERSION,
        "runs": [
            {
                "tool": {
                    "driver": {
                        "name": TOOL,
                        "version": env!("CARGO_PKG_VERSION"),
                        "informationUri": env!("CARGO_PKG_REPOSITORY"),
                        "rules": rules,
                    }
                },
                "results": results,
            }
        ]
    });

    if !passed.complete {
        out["runs"][0]["invocations"] = json!([{
            "executionSuccessful": false,
            "toolExecutionNotifications": [{
                "level": "error",
                "message": {"text": "Incomplete scan. Check source files and dependencies."}
            }]
        }]);
    }
    serde_json::to_string_pretty(&out).expect("diagnostics serialize to SARIF") + "\n"
}

fn rule_descriptor(lint: Lint, levels: &Levels) -> Value {
    json!({
        "id": lint.name(),
        "shortDescription": {
            "text": lint.description(),
        },
        "defaultConfiguration": {
            "enabled": levels.of(lint) != Level::Off,
            "level": levels.of(lint).name(),
        },
    })
}

fn result_json(diagnostic: &Diagnostic, levels: &Levels) -> Value {
    let mut message = diagnostic.message.clone();
    for note in super::fields::notes(diagnostic, false).iter() {
        message.push('\n');
        message.push_str(note);
    }

    let mut out = json!({
        "ruleId": diagnostic.lint.name(),
        "ruleIndex": diagnostic.lint as usize,
        "level": levels.of(diagnostic.lint).name(),
        "message": {
            "text": message,
        },
        "partialFingerprints": {
            format!("{TOOL}/v1"): diagnostic.key,
        },
    });

    if let Some(location) = &diagnostic.location {
        out["locations"] = json!([location_json(location)]);
    }

    if let Picture::Circle { steps, .. } = &diagnostic.picture
        && !steps.is_empty()
    {
        let related: Vec<Value> = steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let mut entry = location_json(&step.site);
                entry["id"] = json!(index + 1);
                entry["message"] = json!({
                    "text": format!("`{}`: {}", step.member, step.uses),
                });
                entry
            })
            .collect();
        out["relatedLocations"] = json!(related);
    }

    out
}

fn location_json(location: &Location) -> Value {
    json!({
        "physicalLocation": {
            "artifactLocation": {
                "uri": artifact_uri(&location.file),
            },
            "region": {
                "startLine": location.line.max(1),
                "startColumn": 1,
            },
        }
    })
}

fn artifact_uri(file: &str) -> String {
    let mut uri = String::with_capacity(file.len());
    for byte in file.bytes() {
        match byte {
            b'/' | b'\\' => uri.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(char::from(byte));
            }
            _ => write!(uri, "%{byte:02X}").expect("writing to a String"),
        }
    }
    uri
}
