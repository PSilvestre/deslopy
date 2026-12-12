//! Explicit API declarations identify interfaces for callers outside the project.

use pulldown_cmark::{Event, Parser, Tag};
use ruff_db::system::SystemPathBuf;

use crate::Error;
use std::collections::HashSet;

pub(super) fn read(pages: &[SystemPathBuf]) -> Result<HashSet<String>, Error> {
    let mut names = HashSet::new();
    for page in pages {
        let bytes =
            std::fs::read(page.as_std_path()).map_err(|e| Error::new(format!("{page}: {e}")))?;
        let text = String::from_utf8_lossy(&bytes);
        if page.extension() == Some("md") {
            markdown(&text, &mut names);
        } else {
            sphinx(&text, &mut names);
        }
    }
    Ok(names)
}

fn markdown(text: &str, names: &mut HashSet<String>) {
    if !text.contains(":::") {
        return;
    }
    // Paragraphs exclude fenced and indented code examples.
    for (event, span) in Parser::new(text).into_offset_iter() {
        if matches!(event, Event::Start(Tag::Paragraph)) {
            for line in text[span].lines() {
                if let Some(name) = line.strip_prefix("::: ").map(str::trim)
                    && name.contains('.')
                {
                    names.insert(name.to_owned());
                }
            }
        }
    }
}

fn sphinx(text: &str, names: &mut HashSet<String>) {
    let mut module = "";
    for line in text.lines() {
        let Some((directive, value)) = line.strip_prefix(".. ").and_then(|s| s.split_once("::"))
        else {
            continue;
        };
        let name = value.split('(').next().unwrap_or_default().trim();
        match directive {
            "currentmodule" | "py:currentmodule" | "py:module" => module = name,
            "autoclass" | "autofunction" | "automethod" | "py:class" | "py:function"
            | "py:method" => {
                let relative = !name.contains('.')
                    || (directive.ends_with("method") && name.matches('.').count() == 1);
                if !module.is_empty() && relative {
                    names.insert(format!("{module}.{name}"));
                } else if name.contains('.') {
                    names.insert(name.to_owned());
                }
            }
            _ => {}
        }
    }
}
