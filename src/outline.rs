//! `index.outline`: the definitions of each code file and the headings of each Markdown file,
//! which `knowledge.tree`, `knowledge.grep` and `retrieval.outline` read (docs/index.md 4.3).
//!
//! The legacy build writes the outlines of a build to `outline.json` in its index directory.

use std::path::Path;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

use crate::chunk_code::{Definition, Grammar};

/// The file the legacy build writes the outlines to, in its index directory.
pub(crate) const FILE: &str = "outline.json";

/// What makes the outlines: another grammar or Markdown parser can outline differently.
pub(crate) fn version() -> String {
    format!(
        "outline-v1; {}; pulldown-cmark 0.13",
        crate::chunk_code::GRAMMARS
    )
}

/// The outline of one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Outline {
    pub source: String,
    pub path: String,
    /// `rust`, `python`, … or `markdown`.
    pub language: String,
    /// The lines of the file.
    pub lines: u32,
    pub definitions: Vec<Definition>,
}

/// The outlines of a build: how they were made, and one per file outlined, by source and path.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct OutlineIndex {
    pub version: String,
    pub files: Vec<Outline>,
}

impl OutlineIndex {
    /// The outlines saved with a build, if it has them.
    pub(crate) fn load(directory: &Path) -> Option<Self> {
        let bytes = std::fs::read(directory.join(FILE)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The outline of a file.
    pub(crate) fn get(&self, source: &str, path: &str) -> Option<&Outline> {
        self.files
            .binary_search_by(|outline| {
                (outline.source.as_str(), outline.path.as_str()).cmp(&(source, path))
            })
            .ok()
            .map(|index| &self.files[index])
    }
}

/// The lines of a text, as an editor counts them: a last line break ends a line.
pub(crate) fn line_count(content: &str) -> u32 {
    content.lines().count() as u32
}

/// Whether a path is Markdown.
pub(crate) fn markdown(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// The outline of a file: of code in a language Tree-sitter reads, or of Markdown. None for the
/// other files.
pub(crate) fn read(source: &str, path: &str, content: &str) -> Option<Outline> {
    let (language, definitions) = match Grammar::of(path) {
        Some(grammar) => (
            grammar.name().to_owned(),
            crate::chunk_code::outline(content, grammar)?,
        ),
        None if markdown(path) => ("markdown".to_owned(), headings(content)),
        None => return None,
    };
    Some(Outline {
        source: source.to_owned(),
        path: path.to_owned(),
        language,
        lines: line_count(content),
        definitions,
    })
}

fn level(level: HeadingLevel) -> usize {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// The headings of Markdown as definitions of kind `heading`: each reaches to the line before the
/// next heading of its level or above, and is in the nearest heading above it of a higher level.
/// A `#` in a code block is not a heading.
fn headings(content: &str) -> Vec<Definition> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(content.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let line_of = |byte: usize| starts.partition_point(|&start| start <= byte) as u32;
    let total = line_count(content);
    // (level, title, first line)
    let mut found: Vec<(usize, String, u32)> = Vec::new();
    let mut open: Option<(usize, String, u32)> = None;
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level: at, .. }) => {
                open = Some((level(at), String::new(), line_of(range.start)));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, title, _)) = open.as_mut() {
                    title.push_str(&text);
                }
            }
            Event::End(TagEnd::Heading(_)) => found.extend(open.take()),
            _ => {}
        }
    }
    let mut definitions: Vec<Definition> = Vec::new();
    // The positions of the headings each level is in, from the top.
    let mut around: Vec<(usize, u32)> = Vec::new();
    for (index, (at, title, first)) in found.iter().enumerate() {
        let next = found[index + 1..]
            .iter()
            .find(|(other, _, _)| other <= at)
            .map_or(total, |(_, _, line)| line - 1);
        while around.last().is_some_and(|(level, _)| level >= at) {
            around.pop();
        }
        let title = title.trim().to_owned();
        definitions.push(Definition {
            label: format!("{} {title}", "#".repeat(*at))
                .chars()
                .take(120)
                .collect(),
            name: title,
            kind: "heading".to_owned(),
            lines: [*first, next.max(*first)],
            parent: around.last().map(|(_, position)| *position),
        });
        around.push((*at, index as u32));
    }
    definitions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_markdown_headings_but_not_code_blocks() {
        let readme = "# api\n\nIntro.\n\n## Setup\n\n```sh\n# not a heading\n```\n\n### Docker\n\nRun it.\n\n## Usage\n\nCall it.\n";
        let outline = read("docs", "README.md", readme).unwrap();
        assert_eq!(outline.language, "markdown");
        assert_eq!(outline.lines, 17);
        let brief: Vec<_> = outline
            .definitions
            .iter()
            .map(|d| (d.label.as_str(), d.lines, d.parent))
            .collect();
        assert_eq!(
            brief,
            [
                ("# api", [1, 17], None),
                ("## Setup", [5, 14], Some(0)),
                ("### Docker", [11, 14], Some(1)),
                ("## Usage", [15, 17], Some(0)),
            ]
        );
        assert!(read("docs", "notes.txt", "# no").is_none());
        let code = read("docs", "src/pump.rs", "fn check() {}\n").unwrap();
        assert_eq!((code.language.as_str(), code.lines), ("rust", 1));
    }
}
