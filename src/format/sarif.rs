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
            "text": short_description(lint),
        },
        "defaultConfiguration": {
            "enabled": levels.of(lint) != Level::Off,
            "level": levels.of(lint).name(),
        },
    })
}

fn rule_index(lint: Lint) -> usize {
    Lint::ALL
        .iter()
        .position(|&candidate| candidate == lint)
        .expect("every lint is listed in Lint::ALL")
}

fn short_description(lint: Lint) -> &'static str {
    match lint {
        Lint::ModuleCycle => "Modules depend on each other in a cycle",
        Lint::Tangle => {
            "Items depend on each other in a cycle across modules or beyond what fits in mind"
        }
        Lint::FieldLeak => "A class attribute is worked on outside its class",
        Lint::Navigation => "Code outside a class reaches through one of its parts",
        Lint::ShallowModule => {
            "A module exposes too much of its interface relative to what it hides"
        }
        Lint::WideDirectory => "A directory holds too many files and subdirectories",
        Lint::LongFile => "A source file exceeds the maximum line count",
        Lint::CompatShim => "Code is kept only for old callers",
        Lint::OverValidation => "A function checks for a value that no caller passes",
        Lint::CommentNoise => "A comment points elsewhere, keeps history or repeats its code",
        Lint::LoneInterface => "An interface has one implementation",
        Lint::TemporalInterface => "A class makes its callers call its methods in an order",
        Lint::DataclassCopy => "A second constructor changes one dataclass field",
        Lint::RepeatedStateScope => "Methods save and restore the same temporary state",
        Lint::RepeatedProperty => "Properties repeat the same mapping access",
        Lint::RepeatedHandlerChain => "Functions repeat the same ordered handlers",
        Lint::RepeatedTraversal => "Methods repeat the same traversal of their children",
        Lint::RepeatedAdapter => "Functions repeat a capability check and its fallback",
        Lint::ConstructorFamily => "Separate switches choose matching families of constructors",
        Lint::RepeatedOperation => "Independent clients repeat an operation on the same type",
        Lint::DataClump => "Several parameters travel together through multiple calls",
        Lint::UnusedReturn => "All known production calls discard a private function’s result",
        Lint::LiteralFlag => "A function branches on a boolean that each call writes as a literal",
        Lint::PassThroughParameter => {
            "Functions in a row hand a parameter on, and none of them uses it"
        }
        Lint::TimeInTest => "A test waits for real time to pass, or reads the real clock",
        Lint::WideClass => "A class sets up more attributes than a reader can follow",
        Lint::RepeatedSwitch => "Several functions switch on the same kinds",
        Lint::CopiedOverride => "Sibling classes repeat the same statements in an override",
        Lint::ParallelHierarchy => "The subclasses of two classes come in pairs",
        Lint::WallOfText => {
            "Text in the README, a comment or a docstring that a reader cannot scan"
        }
    }
}

fn result_json(diagnostic: &Diagnostic, levels: &Levels) -> Value {
    let mut message = diagnostic.message.clone();
    for note in super::fields::notes(diagnostic, false).iter() {
        message.push('\n');
        message.push_str(note);
    }

    let mut out = json!({
        "ruleId": diagnostic.lint.name(),
        "ruleIndex": rule_index(diagnostic.lint),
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
