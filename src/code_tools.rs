//! `knowledge.tree` and `knowledge.grep`: the shape of the repositories served and the lines that
//! match a pattern, each line with the definition it is in (docs/code.md 5).
//!
//! Both read the indexed text of the documents and the outlines of `index.outline`, never the
//! sources, and return numbered plain text.

use std::collections::{BTreeMap, HashMap};

use regex::{Regex, RegexBuilder};
use serde_json::Value;

use crate::Cancellation;
use crate::chunk_code::Definition;
use crate::outline::{Outline, OutlineIndex};

/// A document of the build served: its source, its path in the source and its indexed text.
pub(crate) struct File {
    pub source: String,
    pub path: String,
    pub content: String,
}

/// A source of the build served, with what was not read of it.
pub(crate) struct Source {
    pub id: String,
    /// Files the build skipped: no loader reads them, or they hold no text to index.
    pub unread: usize,
}

/// What the code tools read: the documents, sorted by source and path, and their outlines.
pub(crate) struct View {
    pub sources: Vec<Source>,
    pub files: Vec<File>,
    pub outline: OutlineIndex,
}

/// Lines longer than this show only the part around the match.
const LONG_LINE: usize = 300;
/// The characters shown before and after the match of a long line.
const AROUND_MATCH: usize = 100;
/// The largest compiled pattern, in bytes.
const PATTERN_LIMIT: usize = 1 << 20;

fn number(arguments: &Value, name: &str, default: usize) -> usize {
    arguments
        .get(name)
        .and_then(Value::as_u64)
        .map_or(default, |value| value as usize)
}

fn flag(arguments: &Value, name: &str, default: bool) -> bool {
    arguments
        .get(name)
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

/// `1,234`.
fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn plural(value: usize, one: &str, many: &str) -> String {
    format!("{} {}", count(value), if value == 1 { one } else { many })
}

fn lines_label(lines: [u32; 2]) -> String {
    if lines[0] == lines[1] {
        format!("L{}", lines[0])
    } else {
        format!("L{}-{}", lines[0], lines[1])
    }
}

/// Where `path` points: an optional source, and the files under a folder or matching a pattern.
struct Scope {
    source: Option<String>,
    rest: String,
    pattern: bool,
}

impl Scope {
    fn new(path: &str, view: &View) -> Self {
        let (source, rest) = match path.split_once(':') {
            Some((source, rest)) if view.sources.iter().any(|known| known.id == source) => {
                (Some(source.to_owned()), rest)
            }
            _ => (None, path),
        };
        let rest = rest.trim().trim_start_matches("./").trim_matches('/');
        // `.` is the root too, as agents write it (docs/code.md 5.1).
        let rest = if rest == "." { "" } else { rest };
        // A source named alone is its root, unless a folder or file has that name.
        let (source, rest) = if source.is_none()
            && view.sources.iter().any(|known| known.id == rest)
            && !view.files.iter().any(|file| {
                file.path == rest
                    || file
                        .path
                        .strip_prefix(rest)
                        .is_some_and(|tail| tail.starts_with('/'))
            }) {
            (Some(rest.to_owned()), "")
        } else {
            (source, rest)
        };
        Self {
            source,
            pattern: rest.contains(['*', '?', '[', '{']),
            rest: rest.to_owned(),
        }
    }

    fn contains(&self, file: &File) -> bool {
        if self
            .source
            .as_ref()
            .is_some_and(|source| *source != file.source)
        {
            return false;
        }
        if self.rest.is_empty() {
            return true;
        }
        if self.pattern {
            return crate::glob::matches(&file.path, &self.rest);
        }
        file.path == self.rest
            || file
                .path
                .strip_prefix(self.rest.as_str())
                .is_some_and(|tail| tail.starts_with('/'))
    }

    /// The folders `path` names, which the depth counts from.
    fn base(&self, files: &[&File]) -> usize {
        if self.rest.is_empty() {
            return 0;
        }
        let segments: Vec<&str> = self.rest.split('/').collect();
        if self.pattern {
            return segments
                .iter()
                .take_while(|segment| !segment.contains(['*', '?', '[', '{']))
                .count();
        }
        // A file names the folder it is in.
        if files.iter().any(|file| file.path == self.rest) {
            segments.len() - 1
        } else {
            segments.len()
        }
    }
}

/// A folder of the tree: its folders and files, with the files and lines under it.
#[derive(Default)]
struct Folder<'a> {
    folders: BTreeMap<String, Folder<'a>>,
    files: Vec<(&'a str, &'a File, u32)>,
    file_count: usize,
    line_count: usize,
}

impl<'a> Folder<'a> {
    fn add(&mut self, segments: &[&'a str], file: &'a File, lines: u32) {
        self.file_count += 1;
        self.line_count += lines as usize;
        match segments {
            [name] => self.files.push((name, file, lines)),
            [folder, rest @ ..] => self
                .folders
                .entry((*folder).to_owned())
                .or_default()
                .add(rest, file, lines),
            [] => {}
        }
    }
}

/// How much of the tree to show.
#[derive(Clone, Copy)]
struct Detail {
    /// Folders at this level or above are opened.
    open: usize,
    /// The definitions under the files, or only how many.
    definitions: bool,
}

fn render_definitions(out: &mut String, outline: &Outline, indent: usize) {
    let definitions = &outline.definitions;
    // The depth of each definition: 0 for those in no other.
    let mut depth = vec![0usize; definitions.len()];
    for (index, definition) in definitions.iter().enumerate() {
        if let Some(parent) = definition.parent {
            depth[index] = depth[parent as usize] + 1;
        }
    }
    for (index, definition) in definitions.iter().enumerate() {
        if depth[index] > 1 {
            continue;
        }
        // The definitions deeper than two levels are counted on the one they are in.
        let inside = if depth[index] == 1 {
            let mut inside = 0;
            for (other, item) in definitions.iter().enumerate().skip(index + 1) {
                let mut parent = item.parent;
                let mut within = false;
                while let Some(at) = parent {
                    if at as usize == index {
                        within = true;
                        break;
                    }
                    parent = definitions[at as usize].parent;
                }
                if within {
                    inside += 1;
                } else if depth[other] <= 1 {
                    break;
                }
            }
            inside
        } else {
            0
        };
        out.push_str(&" ".repeat(indent + 2 * depth[index]));
        out.push_str(&definition.label);
        out.push_str("  ");
        out.push_str(&lines_label(definition.lines));
        if inside > 0 {
            out.push_str(&format!("  (+{inside} inside)"));
        }
        out.push('\n');
    }
}

fn render_folder(
    out: &mut String,
    folder: &Folder<'_>,
    level: usize,
    indent: usize,
    detail: Detail,
    outlines: &OutlineIndex,
) {
    for (name, child) in &folder.folders {
        out.push_str(&format!(
            "{}{name}/ ({}, {})\n",
            " ".repeat(indent),
            plural(child.file_count, "file", "files"),
            plural(child.line_count, "line", "lines"),
        ));
        if level + 1 <= detail.open {
            render_folder(out, child, level + 1, indent + 2, detail, outlines);
        }
    }
    for (name, file, lines) in &folder.files {
        let outline = outlines.get(&file.source, &file.path);
        let defined = outline.map_or(0, |outline| outline.definitions.len());
        out.push_str(&" ".repeat(indent));
        out.push_str(name);
        if detail.definitions || defined == 0 {
            out.push_str(&format!(
                " ({})\n",
                plural(*lines as usize, "line", "lines")
            ));
            if let Some(outline) = outline.filter(|_| detail.definitions) {
                render_definitions(out, outline, indent + 2);
            }
        } else {
            let noun = if outline.is_some_and(|outline| outline.language == "markdown") {
                plural(defined, "heading", "headings")
            } else {
                plural(defined, "definition", "definitions")
            };
            out.push_str(&format!(
                " ({}, {noun})\n",
                plural(*lines as usize, "line", "lines")
            ));
        }
    }
}

fn file_lines(file: &File, outlines: &OutlineIndex) -> u32 {
    outlines.get(&file.source, &file.path).map_or_else(
        || crate::outline::line_count(&file.content),
        |outline| outline.lines,
    )
}

/// The sources a map describes, the top folders of each, and the extensions of each.
const MAP_SOURCES: usize = 5;
const MAP_FOLDERS: usize = 6;
const MAP_EXTENSIONS: usize = 3;

/// The map of the code a project holds, for the description of its search (docs/code.md 5.5):
/// by source, the files, the top folders and the most common extensions.
pub(crate) fn map(view: &View) -> String {
    // The most common names first, then in the order of their names.
    fn most(counts: HashMap<&str, usize>, take: usize) -> (Vec<String>, usize) {
        let mut counts: Vec<(&str, usize)> = counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let more = counts.len().saturating_sub(take);
        let shown = counts
            .into_iter()
            .take(take)
            .map(|(name, files)| format!("{name} ({})", count(files)))
            .collect();
        (shown, more)
    }
    let mut parts = Vec::new();
    for source in view.sources.iter().take(MAP_SOURCES) {
        let files: Vec<&File> = view
            .files
            .iter()
            .filter(|file| file.source == source.id)
            .collect();
        let mut folders: HashMap<&str, usize> = HashMap::new();
        let mut extensions: HashMap<&str, usize> = HashMap::new();
        let mut top = 0;
        for file in &files {
            match file.path.split_once('/') {
                Some((folder, _)) => *folders.entry(folder).or_default() += 1,
                None => top += 1,
            }
            let name = file.path.rsplit('/').next().unwrap_or(&file.path);
            if let Some((stem, extension)) = name.rsplit_once('.')
                && !stem.is_empty()
            {
                *extensions.entry(extension).or_default() += 1;
            }
        }
        let (mut shown, more) = most(folders, MAP_FOLDERS);
        if more > 0 {
            shown.push(format!("{more} more"));
        }
        if top > 0 {
            shown.push(format!("{} at the top", plural(top, "file", "files")));
        }
        let (extensions, _) = most(extensions, MAP_EXTENSIONS);
        let extensions: Vec<String> = extensions.iter().map(|text| format!(".{text}")).collect();
        let mut part = format!(
            "{} ({}): {}",
            source.id,
            plural(files.len(), "file", "files"),
            shown.join(", ")
        );
        if !extensions.is_empty() {
            part.push_str(&format!("; mostly {}", extensions.join(", ")));
        }
        parts.push(part);
    }
    let rest: Vec<&str> = view
        .sources
        .iter()
        .skip(MAP_SOURCES)
        .map(|source| source.id.as_str())
        .collect();
    let mut out = format!("It holds the code of {}.", parts.join(". "));
    if !rest.is_empty() {
        out.push_str(&format!(" Also {}.", rest.join(", ")));
    }
    out
}

/// What a path that matches no file says, with how to write one.
pub(crate) fn no_files(view: &View, path: &str) -> String {
    let known: Vec<&str> = view
        .sources
        .iter()
        .map(|source| source.id.as_str())
        .collect();
    format!(
        "No files match path {path}. The sources are {}; write a folder such as src, or a pattern such as src/**/*.rs, optionally after a source and a colon.\n",
        known.join(", ")
    )
}

/// `knowledge.tree`: the files and their definitions, as a tree under each source.
pub(crate) fn tree(view: &View, arguments: &Value) -> Result<String, String> {
    let path = arguments.get("path").and_then(Value::as_str).unwrap_or("");
    let depth = number(arguments, "depth", 2);
    let definitions = flag(arguments, "definitions", true);
    let max_chars = number(arguments, "max_chars", 6000);
    let scope = Scope::new(path, view);
    let chosen: Vec<&File> = view
        .files
        .iter()
        .filter(|file| scope.contains(file))
        .collect();
    if chosen.is_empty() {
        return Ok(no_files(view, path));
    }
    let base = scope.base(&chosen);
    let mut roots: Vec<(&Source, Folder<'_>)> = Vec::new();
    for source in &view.sources {
        let mut root = Folder::default();
        for file in chosen.iter().filter(|file| file.source == source.id) {
            let segments: Vec<&str> = file.path.split('/').collect();
            root.add(&segments, file, file_lines(file, &view.outline));
        }
        if root.file_count > 0 {
            roots.push((source, root));
        }
    }
    let heading = |source: &Source| {
        let (files, lines) = view
            .files
            .iter()
            .filter(|file| file.source == source.id)
            .fold((0, 0), |(files, lines), file| {
                (files + 1, lines + file_lines(file, &view.outline) as usize)
            });
        let unread = if source.unread > 0 {
            format!("; {} not read", plural(source.unread, "file", "files"))
        } else {
            String::new()
        };
        format!(
            "{} ({}, {}{unread})\n",
            source.id,
            plural(files, "file", "files"),
            plural(lines, "line", "lines")
        )
    };
    let render = |detail: Detail| {
        let mut out = String::new();
        for (source, root) in &roots {
            out.push_str(&heading(source));
            render_folder(&mut out, root, 0, 2, detail, &view.outline);
        }
        out
    };
    // Close from the deepest: the definitions first, then the folders, keeping the tree.
    let mut detail = Detail {
        open: base + depth,
        definitions,
    };
    let mut out = render(detail);
    let mut notes = Vec::new();
    if out.chars().count() > max_chars && detail.definitions {
        detail.definitions = false;
        out = render(detail);
        notes.push("definitions are counted; give a narrower path to list them");
    }
    while out.chars().count() > max_chars && detail.open > base {
        detail.open -= 1;
        out = render(detail);
        if !notes.contains(&"deep folders are closed; give a folder as path to open it") {
            notes.push("deep folders are closed; give a folder as path to open it");
        }
    }
    if out.chars().count() > max_chars {
        out = out.chars().take(max_chars).collect();
        if let Some(end) = out.rfind('\n') {
            out.truncate(end + 1);
        }
        notes.push("the tree is cut at max_chars; give a narrower path");
    }
    if !notes.is_empty() {
        out.push_str(&format!("({}.)\n", notes.join("; ")));
    }
    Ok(out)
}

/// The definitions a line is in, outermost first, and the range of the innermost.
fn enclosing(outline: &Outline, line: u32) -> Option<(String, [u32; 2])> {
    let definitions: &[Definition] = &outline.definitions;
    let innermost = definitions
        .iter()
        .enumerate()
        .filter(|(_, definition)| definition.lines[0] <= line && line <= definition.lines[1])
        .max_by_key(|(_, definition)| definition.lines[0])?
        .0;
    let mut chain = vec![definitions[innermost].label.as_str()];
    let mut parent = definitions[innermost].parent;
    while let Some(at) = parent {
        chain.push(&definitions[at as usize].label);
        parent = definitions[at as usize].parent;
    }
    chain.reverse();
    Some((chain.join(" > "), definitions[innermost].lines))
}

/// A line of a match, the part around the match when it is long. Without the lines around it,
/// its indentation says nothing and is left out.
fn shown(line: &str, pattern: &Regex, indented: bool) -> String {
    let line = line.trim_end_matches('\r');
    let line = if indented { line } else { line.trim_start() };
    if line.chars().count() <= LONG_LINE {
        return line.to_owned();
    }
    let at = pattern.find(line).map_or(0, |found| found.start());
    let before: String = line[..at]
        .chars()
        .rev()
        .take(AROUND_MATCH)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let after: String = line[at..].chars().take(AROUND_MATCH).collect();
    format!("…{before}{after}…")
}

/// `knowledge.grep`: the lines that match a pattern, by file, each with the definition it is in.
pub(crate) fn grep(
    view: &View,
    arguments: &Value,
    cancel: &Cancellation,
) -> Result<String, String> {
    let text = arguments
        .get("pattern")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if text.is_empty() {
        return Err("Give a pattern to search for.".into());
    }
    let literal = flag(arguments, "literal", false);
    let source = if literal {
        regex::escape(text)
    } else {
        text.to_owned()
    };
    let pattern = RegexBuilder::new(&source)
        .case_insensitive(flag(arguments, "ignore_case", false))
        .size_limit(PATTERN_LIMIT)
        .dfa_size_limit(PATTERN_LIMIT * 4)
        .build()
        .map_err(|error| {
            format!("The pattern is not a regular expression: {error}. Set literal to search for the text as written.")
        })?;
    let path = arguments.get("path").and_then(Value::as_str).unwrap_or("");
    let around = number(arguments, "around", 0);
    let limit = number(arguments, "limit", 50);
    let max_chars = number(arguments, "max_chars", 8000);
    let scope = Scope::new(path, view);
    let mut out = String::new();
    let (mut matches, mut files, mut shown_matches) = (0usize, 0usize, 0usize);
    let mut stopped = false;
    for file in view.files.iter().filter(|file| scope.contains(file)) {
        if cancel.check().is_err() {
            stopped = true;
            break;
        }
        if !pattern.is_match(&file.content) {
            continue;
        }
        let lines: Vec<&str> = file.content.lines().collect();
        let hits: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| pattern.is_match(line))
            .map(|(index, _)| index)
            .collect();
        if hits.is_empty() {
            continue;
        }
        files += 1;
        matches += hits.len();
        if shown_matches >= limit {
            continue;
        }
        let outline = view.outline.get(&file.source, &file.path);
        out.push_str(&format!("{}:{}\n", file.source, file.path));
        let mut last: Option<usize> = None;
        for &hit in &hits {
            if shown_matches >= limit {
                break;
            }
            shown_matches += 1;
            let from = hit.saturating_sub(around);
            let to = (hit + around).min(lines.len() - 1);
            let start = match last {
                Some(end) if from <= end + 1 => end + 1,
                Some(_) => {
                    out.push_str("  --\n");
                    from
                }
                None => from,
            };
            for index in start..=to {
                let number = index + 1;
                if hits.binary_search(&index).is_ok() {
                    let context = outline
                        .and_then(|outline| enclosing(outline, number as u32))
                        .map_or(String::new(), |(chain, lines)| {
                            format!("[{chain}  #{}]  ", lines_label(lines))
                        });
                    out.push_str(&format!(
                        "  L{number}  {context}{}\n",
                        shown(lines[index], &pattern, around > 0)
                    ));
                } else {
                    out.push_str(&format!(
                        "  L{number}-  {}\n",
                        shown(lines[index], &pattern, true)
                    ));
                }
            }
            last = Some(to.max(last.unwrap_or(0)));
        }
    }
    if matches == 0 && !stopped {
        return Ok(format!(
            "No lines match {text}{}.\n",
            if path.is_empty() {
                String::new()
            } else {
                format!(" in {path}")
            }
        ));
    }
    let mut footer = if shown_matches < matches {
        format!(
            "Showing the first {} of {} in {}. Narrow with path or a longer pattern, or raise limit.\n",
            count(shown_matches),
            plural(matches, "match", "matches"),
            plural(files, "file", "files")
        )
    } else {
        format!(
            "{} in {}.\n",
            plural(matches, "match", "matches"),
            plural(files, "file", "files")
        )
    };
    if stopped {
        footer.push_str("Stopped before the end: the search took too long. Narrow with path.\n");
    }
    if out.chars().count() + footer.chars().count() > max_chars {
        out = out
            .chars()
            .take(max_chars.saturating_sub(footer.chars().count() + 60))
            .collect();
        if let Some(end) = out.rfind('\n') {
            out.truncate(end + 1);
        }
        out.push_str("(cut at max_chars; narrow with path or limit)\n");
    }
    out.push_str(&footer);
    Ok(out)
}

/// The places a code search returns by default, and at most.
const PLACES: usize = 10;
const MOST_PLACES: usize = 50;
/// The lines of a place that match the query, at most.
const MATCHED_LINES: usize = 2;
/// A matched line longer than this is cut.
const MATCHED_CHARS: usize = 160;
/// A definition longer than this is too wide a place: the chunk is the place instead.
const WIDE_PLACE: u32 = 150;
/// Words of a query that say nothing of where to look.
const LIGHT_WORDS: [&str; 24] = [
    "the", "and", "for", "with", "from", "this", "that", "not", "are", "was", "were", "when",
    "what", "where", "which", "should", "would", "could", "into", "does", "but", "has", "have",
    "can",
];

/// A code search: `knowledge.search` of a project with outlines (docs/code.md 5.4).
pub(crate) struct SearchRequest {
    pub focus_code: bool,
    pub code_ranges: usize,
    pub code_range_radius: u32,
    pub query: String,
    pub path: String,
    /// The files to search, or `None` for all of them.
    pub files: Option<Vec<(String, String)>>,
    /// The places to return.
    pub limit: usize,
    /// The chunks to take from the search: more than the places, since several make one.
    pub fetch: usize,
}

impl SearchRequest {
    pub(crate) fn new(view: &View, arguments: &Value) -> Result<Self, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if query.is_empty() {
            return Err("Enter a search query.".into());
        }
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let limit = number(arguments, "limit", PLACES).clamp(1, MOST_PLACES);
        let scope = Scope::new(&path, view);
        let files = (scope.source.is_some() || !scope.rest.is_empty()).then(|| {
            view.files
                .iter()
                .filter(|file| scope.contains(file))
                .map(|file| (file.source.clone(), file.path.clone()))
                .collect()
        });
        Ok(Self {
            focus_code: false,
            code_ranges: 0,
            code_range_radius: 1,
            query,
            path,
            files,
            limit,
            fetch: (limit * 5).min(100),
        })
    }
}

/// A place a code search found: a definition, or the lines of a chunk outside one.
struct Place {
    rank: usize,
    label: String,
    lines: [u32; 2],
    /// The lines of the chunk that was found, where the matched lines are looked for.
    found: [u32; 2],
}

/// The words of a query to look for in the lines of a place, in lower case.
pub(crate) fn query_words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| word.chars().count() >= 3)
    {
        let word = word.to_lowercase();
        if !LIGHT_WORDS.contains(&word.as_str()) && !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// The lines of `found` with words of the query, with how many, the most first.
fn scored_lines<'a>(
    content: &'a str,
    found: [u32; 2],
    words: &[String],
    focus: bool,
) -> Vec<(usize, u32, &'a str)> {
    let mut scored: Vec<(usize, u32, &str)> = content
        .lines()
        .enumerate()
        .map(|(index, line)| (index as u32 + 1, line))
        .filter(|(number, _)| found[0] <= *number && *number <= found[1])
        .filter_map(|(number, line)| {
            let lower = line.to_lowercase();
            let hits = words
                .iter()
                .filter(|word| lower.contains(word.as_str()))
                .count();
            if hits == 0 {
                return None;
            }
            // Prefer complete identifiers to substrings, without counting repeats.
            let exact = if focus {
                let tokens: std::collections::HashSet<_> = lower
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .collect();
                words
                    .iter()
                    .filter(|word| tokens.contains(word.as_str()))
                    .count()
            } else {
                0
            };
            Some((hits + exact, number, line))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
}

/// The lines of `found` with the most words of the query, at most `MATCHED_LINES`, in order.
fn matched_lines(
    content: &str,
    found: [u32; 2],
    words: &[String],
    focus: bool,
) -> Vec<(u32, String)> {
    let mut scored = scored_lines(content, found, words, focus);
    // In the same definition, prefer a second line adding a new query term.
    if focus && scored.len() > 2 {
        let (_, anchor, line) = scored[0];
        let lower = line.to_lowercase();
        let missing: Vec<_> = words
            .iter()
            .filter(|w| !lower.contains(w.as_str()))
            .collect();
        scored[1..].sort_by_cached_key(|(score, n, line)| {
            let lower = line.to_lowercase();
            let extra = missing
                .iter()
                .filter(|w| lower.contains(w.as_str()))
                .count();
            (
                std::cmp::Reverse((*score + 2 * extra, extra)),
                n.abs_diff(anchor),
            )
        });
    }
    scored.truncate(MATCHED_LINES);
    if !focus {
        scored.sort_by_key(|(_, number, _)| *number);
    }
    scored
        .into_iter()
        .map(|(_, number, line)| {
            let line = line.trim();
            let shown = if line.chars().count() > MATCHED_CHARS {
                let cut: String = line.chars().take(MATCHED_CHARS).collect();
                format!("{cut}…")
            } else {
                line.to_owned()
            };
            (number, shown)
        })
        .collect()
}

/// Greedily cover separate sites. Avoid presenting the space between them as evidence.
pub(crate) fn sites(
    content: &str,
    bounds: [u32; 2],
    words: &[String],
    limit: usize,
    radius: u32,
) -> Vec<[u32; 2]> {
    let mut selected = Vec::<[u32; 2]>::new();
    let last = bounds[1].min(content.lines().count() as u32);
    for (_, line, _) in scored_lines(content, bounds, words, true) {
        let span = [
            line.saturating_sub(radius).max(bounds[0]).max(1),
            line.saturating_add(radius).min(last),
        ];
        if selected.iter().any(|s| s[0] <= span[1] && span[0] <= s[1]) {
            continue;
        }
        selected.push(span);
        if selected.len() == limit {
            break;
        }
    }
    selected
}

fn site_kind(line: &str, words: &[String]) -> &'static str {
    let lower = line.to_lowercase();
    let mut tokens = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty());
    if tokens.any(|s| {
        matches!(
            s,
            "fn" | "function"
                | "def"
                | "class"
                | "struct"
                | "interface"
                | "func"
                | "trait"
                | "enum"
        )
    }) {
        "definition"
    } else if lower.match_indices('(').any(|(i, _)| {
        let id = lower[..i]
            .trim_end()
            .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default();
        words.iter().any(|w| w == id)
    }) {
        "call?"
    } else {
        "reference?"
    }
}

/// The text of a code search: the places found, by file, best first (docs/code.md 5.4).
pub(crate) fn places(view: &View, request: &SearchRequest, found: &Value) -> String {
    let within = if request.path.trim().is_empty() {
        String::new()
    } else {
        format!(" in {}", request.path.trim())
    };
    let words = query_words(&request.query);
    // The places of each file, the files in the order of their best place.
    let mut files: Vec<(&File, Vec<Place>)> = Vec::new();
    let mut count = 0;
    let results = found["results"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for result in results {
        if count == request.limit {
            break;
        }
        let source = &result["evidence"]["source"];
        let (Some(source_id), Some(path)) =
            (source["sourceId"].as_str(), source["objectId"].as_str())
        else {
            continue;
        };
        if request
            .files
            .as_ref()
            .is_some_and(|files| !files.iter().any(|(s, p)| s == source_id && p == path))
        {
            continue;
        }
        let range = &result["evidence"]["range"];
        let start = range["startLine"].as_u64().unwrap_or(1) as u32;
        let end = range["endLine"].as_u64().unwrap_or(u64::from(start)) as u32;
        let Ok(at) = view.files.binary_search_by(|file| {
            (file.source.as_str(), file.path.as_str()).cmp(&(source_id, path))
        }) else {
            continue;
        };
        let file = &view.files[at];
        // The definition around the line that matches best, since a chunk may hold several.
        let best = scored_lines(&file.content, [start, end], &words, request.focus_code)
            .first()
            .map_or(start, |(_, number, _)| *number);
        let (label, lines) = match view
            .outline
            .get(source_id, path)
            .and_then(|outline| enclosing(outline, best))
        {
            Some((chain, lines))
                if lines[1] - lines[0] < WIDE_PLACE || lines[1] - lines[0] <= end - start =>
            {
                (chain, lines)
            }
            Some((chain, _)) => (chain, [start, end]),
            None => ("lines".to_owned(), [start, end]),
        };
        let entry = match files
            .iter()
            .position(|(known, _)| std::ptr::eq(*known, file))
        {
            Some(index) => &mut files[index].1,
            None => {
                files.push((file, Vec::new()));
                &mut files.last_mut().expect("just pushed").1
            }
        };
        if entry.iter().any(|place| place.lines == lines) {
            continue;
        }
        count += 1;
        entry.push(Place {
            rank: count,
            label,
            lines,
            found: [start.max(lines[0]), end.min(lines[1])],
        });
    }
    if count == 0 {
        return format!(
            "No places found for \"{}\"{within}. Search again with other words, or find a name with knowledge.grep.\n",
            request.query
        );
    }
    let mut out = format!(
        "{} for \"{}\"{within}, best first.\n",
        plural(count, "place", "places"),
        request.query
    );
    let mut example = None;
    for (file, places) in &files {
        let lines = file_lines(file, &view.outline);
        out.push_str(&format!(
            "{}:{} ({})\n",
            file.source,
            file.path,
            plural(lines as usize, "line", "lines")
        ));
        for place in places {
            out.push_str(&format!(
                "  [{}] {}  #{}\n",
                place.rank,
                place.label,
                lines_label(place.lines)
            ));
            if place.rank == 1 {
                example = Some(format!(
                    "{}:{}#{}",
                    file.source,
                    file.path,
                    lines_label(place.lines)
                ));
            }
            if request.code_ranges > 0 {
                let spans = sites(
                    &file.content,
                    place.lines,
                    &words,
                    request.code_ranges,
                    request.code_range_radius,
                );
                if !spans.is_empty() {
                    for span in spans {
                        let n = scored_lines(&file.content, span, &words, true)[0].1;
                        let text = file.content.lines().nth(n as usize - 1).unwrap_or_default();
                        out.push_str(&format!(
                            "      {} #{}\n",
                            site_kind(text, &words),
                            lines_label(span)
                        ));
                        for (i, line) in file
                            .content
                            .lines()
                            .enumerate()
                            .take(span[1] as usize)
                            .skip(span[0] as usize - 1)
                        {
                            let excerpt: String = line.chars().take(MATCHED_CHARS).collect();
                            let cut = if excerpt.len() < line.len() {
                                "…"
                            } else {
                                ""
                            };
                            out.push_str(&format!("        {}| {excerpt}{cut}\n", i + 1));
                        }
                    }
                    continue;
                }
            }
            for (number, line) in
                matched_lines(&file.content, place.found, &words, request.focus_code)
            {
                out.push_str(&format!("        {number}| {line}\n"));
            }
        }
    }
    if let Some(example) = example {
        out.push_str(&format!(
            "Read a place whole with knowledge.read and its ref, such as {example}.\n"
        ));
    }
    out
}

pub(crate) fn search_schema() -> String {
    r#"{"type":"object","properties":{"query":{"type":"string","minLength":1,"maxLength":4096,"description":"Words or a question, such as the text of an issue."},"path":{"type":"string","maxLength":1000,"description":"Search only here: a folder or a pattern, optionally after a source and a colon. All by default."},"limit":{"type":"integer","minimum":1,"maximum":50,"description":"The most places to return (default 10)."}},"required":["query"]}"#.to_owned()
}

/// `knowledge.read` of a project with outlines: by a ref only (docs/code.md 5.4).
pub(crate) fn read_schema() -> String {
    r#"{"type":"object","properties":{"ref":{"type":"string","maxLength":1100,"description":"A file and lines, such as docs:src/main.rs#L10-40, or docs:src/main.rs for all of it."},"refs":{"type":"array","maxItems":10,"items":{"type":"string","minLength":1,"maxLength":1100},"description":"More refs to read in the same call."},"around":{"type":"integer","minimum":0,"maximum":1000,"description":"Lines to read before and after too."},"max_chars":{"type":"integer","minimum":100,"maximum":200000,"description":"The most characters to return, for all the refs (default 20000)."}}}"#.to_owned()
}

const SCHEMA: &str = "https://json-schema.org/draft/2020-12/schema";

pub(crate) fn tree_schema() -> String {
    format!(
        r#"{{"type":"object","$schema":"{SCHEMA}","properties":{{"path":{{"type":"string","maxLength":1000,"description":"What to show: a folder such as src, or a pattern such as src/**/*.rs, optionally after a source and a colon, such as docs:src. All by default."}},"depth":{{"type":"integer","minimum":0,"maximum":20,"description":"How many folder levels to open below path (default 2)."}},"definitions":{{"type":"boolean","description":"List the definitions of code files and the headings of Markdown files under them (default true)."}},"max_chars":{{"type":"integer","minimum":200,"maximum":100000,"description":"The most characters to return (default 6000)."}}}}}}"#
    )
}

pub(crate) fn grep_schema() -> String {
    format!(
        r#"{{"type":"object","$schema":"{SCHEMA}","properties":{{"pattern":{{"type":"string","minLength":1,"maxLength":1000,"description":"A regular expression (Rust regex syntax), or text with literal."}},"literal":{{"type":"boolean","description":"Search for pattern as written (default false)."}},"ignore_case":{{"type":"boolean","description":"Ignore upper and lower case (default false)."}},"path":{{"type":"string","maxLength":1000,"description":"Where to search: a folder or a pattern, optionally after a source and a colon. All by default."}},"around":{{"type":"integer","minimum":0,"maximum":50,"description":"Lines to show before and after each match (default 0)."}},"limit":{{"type":"integer","minimum":1,"maximum":1000,"description":"The most matching lines to return (default 50)."}},"max_chars":{{"type":"integer","minimum":200,"maximum":100000,"description":"The most characters to return (default 8000)."}}}},"required":["pattern"]}}"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_sites_have_bounded_numbered_ranges() {
        let words = query_words("pump");
        assert_eq!(
            sites("pump\npump\nx\nx\npump()", [1, 99], &words, 3, 1),
            vec![[1, 2], [4, 5]]
        );
        assert_eq!(site_kind("fn pump()", &words), "definition");
        assert_eq!(site_kind("obj.pump ()", &words), "call?");
        assert_eq!(site_kind("mypump()", &words), "reference?");
    }

    #[test]
    fn focused_lines_keep_scope_and_show_distinct_identifiers() {
        let text = "repump();\npump();\npump();\nvalve();\npump(valve);";
        let words = query_words("pump valve");
        let lines = |focus| {
            matched_lines(text, [1, 4], &words, focus)
                .into_iter()
                .map(|(n, _)| n)
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(false), [1, 2]);
        assert_eq!(lines(true), [2, 4]);
    }

    fn view() -> View {
        let pump = "pub struct Pump;\n\nimpl Pump {\n    /// Checks it.\n    pub fn check(&self) -> bool {\n        true\n    }\n}\n";
        let readme = "# api\n\n## Setup\n\nRun check.\n";
        let mut files = vec![
            File {
                source: "docs".into(),
                path: "src/pump.rs".into(),
                content: pump.into(),
            },
            File {
                source: "docs".into(),
                path: "README.md".into(),
                content: readme.into(),
            },
            File {
                source: "docs".into(),
                path: "src/net/wire.txt".into(),
                content: "a check\n".into(),
            },
        ];
        files.sort_by(|a, b| (&a.source, &a.path).cmp(&(&b.source, &b.path)));
        let mut outlines: Vec<Outline> = files
            .iter()
            .filter_map(|file| crate::outline::read(&file.source, &file.path, &file.content))
            .collect();
        outlines.sort_by(|a, b| (&a.source, &a.path).cmp(&(&b.source, &b.path)));
        View {
            sources: vec![Source {
                id: "docs".into(),
                unread: 2,
            }],
            files,
            outline: OutlineIndex {
                version: String::new(),
                files: outlines,
            },
        }
    }

    fn args(value: &str) -> Value {
        serde_json::from_str(value).unwrap()
    }

    #[test]
    fn shows_the_tree_with_definitions_and_closes_it_to_fit() {
        let view = view();
        assert_eq!(
            tree(&view, &args(r#"{"path":"src"}"#)).unwrap(),
            "docs (3 files, 14 lines; 2 files not read)\n  src/ (2 files, 9 lines)\n    net/ (1 file, 1 line)\n      wire.txt (1 line)\n    pump.rs (8 lines)\n      pub struct Pump;  L1\n      impl Pump  L3-8\n        pub fn check(&self) -> bool  L4-7\n"
        );
        let whole = tree(&view, &args("{}")).unwrap();
        assert!(
            whole.contains("  README.md (5 lines)\n    # api  L1-5\n      ## Setup  L3-5\n"),
            "{whole}"
        );
        // depth 1 from the top: src is listed but not opened.
        let shallow = tree(&view, &args(r#"{"depth":1}"#)).unwrap();
        assert!(shallow.contains("    pump.rs"), "{shallow}");
        assert!(!shallow.contains("      wire.txt"), "{shallow}");
        let small = tree(&view, &args(r#"{"max_chars":200}"#)).unwrap();
        assert!(
            small.contains("pump.rs (8 lines, 3 definitions)"),
            "{small}"
        );
        assert!(
            small.ends_with("give a narrower path to list them.)\n"),
            "{small}"
        );
        assert!(
            tree(&view, &args(r#"{"path":"docs:lib"}"#))
                .unwrap()
                .starts_with("No files match path docs:lib.")
        );
        assert!(
            tree(&view, &args(r#"{"path":"docs:src/**/*.rs"}"#))
                .unwrap()
                .contains("pump.rs")
        );
        // Every way an agent writes the root is the root.
        for root in [".", "/", "./", "docs", "docs:", "docs:."] {
            let path = format!(r#"{{"path":"{root}"}}"#);
            assert_eq!(tree(&view, &args(&path)).unwrap(), whole, "{root}");
        }
    }

    #[test]
    fn greps_lines_with_the_definitions_they_are_in() {
        let view = view();
        let cancel = Cancellation::default();
        assert_eq!(
            grep(&view, &args(r#"{"pattern":"fn check"}"#), &cancel).unwrap(),
            "docs:src/pump.rs\n  L5  [impl Pump > pub fn check(&self) -> bool  #L4-7]  pub fn check(&self) -> bool {\n1 match in 1 file.\n"
        );
        let found = grep(
            &view,
            &args(r#"{"pattern":"CHECK","ignore_case":true,"limit":2}"#),
            &cancel,
        )
        .unwrap();
        assert!(
            found.starts_with("docs:README.md\n  L5  [# api > ## Setup  #L3-5]  Run check.\n"),
            "{found}"
        );
        assert!(found.ends_with("Showing the first 2 of 4 matches in 3 files. Narrow with path or a longer pattern, or raise limit.\n"), "{found}");
        let around = grep(
            &view,
            &args(r#"{"pattern":"true","around":1,"path":"src"}"#),
            &cancel,
        )
        .unwrap();
        assert!(around.contains("  L5-  "), "{around}");
        assert!(
            around
                .contains("  L6  [impl Pump > pub fn check(&self) -> bool  #L4-7]          true\n"),
            "{around}"
        );
        assert!(grep(&view, &args(r#"{"pattern":"("}"#), &cancel).is_err());
        assert_eq!(
            grep(&view, &args(r#"{"pattern":"(","literal":true}"#), &cancel).unwrap(),
            "docs:src/pump.rs\n  L5  [impl Pump > pub fn check(&self) -> bool  #L4-7]  pub fn check(&self) -> bool {\n1 match in 1 file.\n"
        );
        assert_eq!(
            grep(&view, &args(r#"{"pattern":"absent"}"#), &cancel).unwrap(),
            "No lines match absent.\n"
        );
    }
    #[test]
    fn maps_the_code_by_source_with_its_top_folders_and_extensions() {
        assert_eq!(
            map(&view()),
            "It holds the code of docs (3 files): src (2), 1 file at the top; mostly .md (1), .rs (1), .txt (1)."
        );
    }

    #[test]
    fn places_what_a_search_found_by_file_with_the_lines_that_match() {
        let view = view();
        let hit = |path: &str, start: u32, end: u32| {
            serde_json::json!({"evidence": {"source": {"sourceId": "docs", "objectId": path},
                "range": {"startLine": start, "endLine": end}}})
        };
        // Two chunks in check make one place; the README chunk is under its heading.
        let found = serde_json::json!({"results": [
            hit("src/pump.rs", 5, 6), hit("README.md", 3, 5), hit("src/pump.rs", 4, 7)
        ]});
        let request = SearchRequest::new(&view, &args(r#"{"query":"run the check"}"#)).unwrap();
        assert_eq!(request.files, None);
        assert_eq!(
            places(&view, &request, &found),
            "2 places for \"run the check\", best first.\n\
             docs:src/pump.rs (8 lines)\n  [1] impl Pump > pub fn check(&self) -> bool  #L4-7\n        5| pub fn check(&self) -> bool {\n\
             docs:README.md (5 lines)\n  [2] # api > ## Setup  #L3-5\n        5| Run check.\n\
             Read a place whole with knowledge.read and its ref, such as docs:src/pump.rs#L4-7.\n"
        );
        // A path searches only its files, and one that matches none says so.
        let narrowed =
            SearchRequest::new(&view, &args(r#"{"query":"check","path":"src"}"#)).unwrap();
        assert_eq!(
            narrowed.files,
            Some(vec![
                ("docs".to_owned(), "src/net/wire.txt".to_owned()),
                ("docs".to_owned(), "src/pump.rs".to_owned())
            ])
        );
        assert!(!places(&view, &narrowed, &found).contains("README.md"));
        let none = SearchRequest::new(&view, &args(r#"{"query":"check","path":"lib"}"#)).unwrap();
        assert_eq!(none.files, Some(Vec::new()));
        assert!(
            places(&view, &request, &serde_json::json!({"results": []}))
                .starts_with("No places found for \"run the check\".")
        );
        assert!(SearchRequest::new(&view, &args(r#"{"query":" "}"#)).is_err());
        // A chunk of a whole file is placed at the definition of its best line.
        let whole = serde_json::json!({"results": [hit("src/pump.rs", 1, 8)]});
        let check = SearchRequest::new(&view, &args(r#"{"query":"check"}"#)).unwrap();
        assert!(places(&view, &check, &whole).contains(
            "  [1] impl Pump > pub fn check(&self) -> bool  #L4-7\n        4| /// Checks it.\n        5| pub fn check"
        ));
    }
}
