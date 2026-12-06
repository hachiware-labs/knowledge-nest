//! `chunk.code.tree_sitter`: source code split at functions, classes and the other syntax units,
//! each chunk with the definitions around it (docs/transform.md 7.7).
//!
//! Chunks start and end at line starts, so that their line and byte ranges agree as the other
//! chunkers' do. The space and comments before a unit belong to it.

use icu_normalizer::ComposingNormalizerBorrowed;
use tree_sitter::{Language, Node, Parser};

use crate::chunk::TextChunk;
use crate::{ByteRange, LineRange};

/// What identifies the parser and the grammars in chunk keys: another grammar splits differently.
pub(crate) const GRAMMARS: &str = "tree-sitter 0.27.2; rust 0.24.2; python 0.25.0; \
    javascript 0.25.0; typescript 0.23.2; go 0.25.0; java 0.23.5; c 0.24.2; cpp 0.23.4; \
    php 0.25.2; ruby 0.23.1";

/// The extensions of the languages read, which `loader.code` reads by default.
pub(crate) const EXTENSIONS: [&str; 21] = [
    ".rs", ".py", ".js", ".mjs", ".cjs", ".jsx", ".ts", ".mts", ".cts", ".tsx", ".go", ".java",
    ".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".php", ".rb",
];

/// The longest label of a definition, in characters.
const LABEL_CHARS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grammar {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    Go,
    Java,
    C,
    Cpp,
    Php,
    Ruby,
}

/// `path.extname(path).toLowerCase()`.
fn extension(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(0) | None => String::new(),
        Some(index) => name[index..].to_lowercase(),
    }
}

impl Grammar {
    /// The grammar of a file by its extension. `.h` is read as C++, which reads most C too.
    pub(crate) fn of(path: &str) -> Option<Self> {
        Some(match extension(path).as_str() {
            ".rs" => Self::Rust,
            ".py" => Self::Python,
            ".js" | ".mjs" | ".cjs" | ".jsx" => Self::JavaScript,
            ".ts" | ".mts" | ".cts" => Self::TypeScript,
            ".tsx" => Self::Tsx,
            ".go" => Self::Go,
            ".java" => Self::Java,
            ".c" => Self::C,
            ".h" | ".cc" | ".cpp" | ".cxx" | ".hpp" | ".hh" => Self::Cpp,
            ".php" => Self::Php,
            ".rb" => Self::Ruby,
            _ => return None,
        })
    }

    /// The name of the language, as the outline records it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::Go => "go",
            Self::Java => "java",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Php => "php",
            Self::Ruby => "ruby",
        }
    }

    fn language(self) -> Language {
        match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::C => tree_sitter_c::LANGUAGE.into(),
            Self::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Self::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Self::Ruby => tree_sitter_ruby::LANGUAGE.into(),
        }
    }

    /// The kinds of node that define something: functions, methods, classes and the like.
    fn definitions(self) -> &'static [&'static str] {
        match self {
            Self::Rust => &[
                "function_item",
                "impl_item",
                "trait_item",
                "struct_item",
                "enum_item",
                "union_item",
                "mod_item",
                "macro_definition",
            ],
            Self::Python => &["function_definition", "class_definition"],
            Self::JavaScript => &[
                "function_declaration",
                "generator_function_declaration",
                "class_declaration",
                "method_definition",
            ],
            Self::TypeScript | Self::Tsx => &[
                "function_declaration",
                "generator_function_declaration",
                "class_declaration",
                "abstract_class_declaration",
                "method_definition",
                "interface_declaration",
                "enum_declaration",
                "internal_module",
                "module",
            ],
            Self::Go => &[
                "function_declaration",
                "method_declaration",
                "type_declaration",
            ],
            Self::Java => &[
                "class_declaration",
                "interface_declaration",
                "enum_declaration",
                "record_declaration",
                "annotation_type_declaration",
                "method_declaration",
                "constructor_declaration",
            ],
            Self::C => &[
                "function_definition",
                "struct_specifier",
                "enum_specifier",
                "union_specifier",
            ],
            Self::Cpp => &[
                "function_definition",
                "class_specifier",
                "struct_specifier",
                "enum_specifier",
                "union_specifier",
                "namespace_definition",
            ],
            Self::Php => &[
                "function_definition",
                "class_declaration",
                "method_declaration",
                "interface_declaration",
                "trait_declaration",
                "enum_declaration",
                "namespace_definition",
            ],
            Self::Ruby => &[
                "method",
                "singleton_method",
                "class",
                "module",
                "singleton_class",
            ],
        }
    }
}

/// A chunk and the definitions around it, outermost first.
pub(crate) struct CodeChunk {
    pub chunk: TextChunk,
    pub definitions: Vec<String>,
}

/// The rows of a text: where each starts, in bytes and in characters.
struct Rows {
    bytes: Vec<usize>,
    chars: Vec<usize>,
    length: usize,
    total_chars: usize,
}

impl Rows {
    fn new(content: &str) -> Self {
        let (mut bytes, mut chars) = (vec![0], vec![0]);
        let mut count = 0;
        for (index, ch) in content.char_indices() {
            count += 1;
            if ch == '\n' {
                bytes.push(index + 1);
                chars.push(count);
            }
        }
        Self {
            bytes,
            chars,
            length: content.len(),
            total_chars: count,
        }
    }

    /// The number of rows; a text that ends with a line break has an empty last row.
    fn count(&self) -> usize {
        self.bytes.len()
    }

    fn byte(&self, row: usize) -> usize {
        self.bytes.get(row).copied().unwrap_or(self.length)
    }

    /// The characters of rows `[start, end)`.
    fn chars(&self, start: usize, end: usize) -> usize {
        let at = |row: usize| self.chars.get(row).copied().unwrap_or(self.total_chars);
        at(end) - at(start)
    }

    /// The zero-based row of a byte.
    fn row_of(&self, byte: usize) -> usize {
        self.bytes.partition_point(|&start| start <= byte) - 1
    }
}

/// Where a unit starts, with the comments before it; the last row it reaches; and the
/// definitions it is in, outermost first.
struct Unit {
    row: usize,
    end: usize,
    definitions: Vec<String>,
}

struct Splitter<'a> {
    content: &'a str,
    grammar: Grammar,
    rows: &'a Rows,
    max_chars: usize,
    units: Vec<Unit>,
}

impl Splitter<'_> {
    /// The children of a node as units. Comments and attributes join the node after them, and
    /// the first child starts at `leading` when its parent's unit started there.
    fn children(&mut self, parent: Node<'_>, definitions: &[String], leading: Option<usize>) {
        let mut cursor = parent.walk();
        let children: Vec<Node<'_>> = parent.children(&mut cursor).collect();
        let mut waiting = leading;
        for child in children {
            if attaches(child.kind()) {
                waiting.get_or_insert(child.start_position().row);
                continue;
            }
            let row = waiting.take().unwrap_or(child.start_position().row);
            self.node(child, row, definitions);
        }
        if let Some(row) = waiting {
            self.units.push(Unit {
                row,
                end: row,
                definitions: definitions.to_vec(),
            });
        }
    }

    fn node(&mut self, node: Node<'_>, row: usize, outer: &[String]) {
        let mut definitions = outer.to_vec();
        definitions.extend(self.definition(node));
        let anchor = node.start_position().row;
        let end = node.end_position();
        // A node that ends with a line break ends at the start of the next row.
        let last = if end.column == 0 && end.row > anchor {
            end.row - 1
        } else {
            end.row
        };
        if self.rows.chars(row, last + 1) <= self.max_chars || anchor == last {
            self.units.push(Unit {
                row,
                end: last,
                definitions,
            });
        } else if node.child_count() > 0 {
            self.children(node, &definitions, Some(row));
        } else {
            // A long node without children, such as a string: whole lines up to the limit.
            let mut length = 0;
            self.units.push(Unit {
                row,
                end: anchor,
                definitions: definitions.clone(),
            });
            for line in anchor..=last {
                let chars = self.rows.chars(line, line + 1);
                if length > 0 && length + chars > self.max_chars {
                    self.units.push(Unit {
                        row: line,
                        end: line,
                        definitions: definitions.clone(),
                    });
                    length = 0;
                }
                length += chars;
            }
        }
    }

    fn definition(&self, node: Node<'_>) -> Option<String> {
        defined(node, self.grammar, self.content).map(|(_, label)| label)
    }
}

/// The node a node that defines something defines, and its label: its first line. A decorated
/// definition or a template is labelled by what it wraps, and an export by its own first line.
/// The chunker and the outline both decide definitions by this (docs/index.md 4.3).
fn defined<'tree>(
    node: Node<'tree>,
    grammar: Grammar,
    content: &str,
) -> Option<(Node<'tree>, String)> {
    let kind = node.kind();
    if matches!(
        kind,
        "decorated_definition" | "template_declaration" | "export_statement"
    ) {
        let mut cursor = node.walk();
        let (inner, label) = node
            .named_children(&mut cursor)
            .find_map(|child| defined(child, grammar, content))?;
        return Some(if kind == "export_statement" {
            (inner, first_line(node, content))
        } else {
            (inner, label)
        });
    }
    if !grammar.definitions().contains(&kind) {
        return None;
    }
    // `struct point *p` names a struct; only one with a body defines it.
    if kind.ends_with("_specifier") && node.child_by_field_name("body").is_none() {
        return None;
    }
    Some((node, first_line(node, content)))
}

fn first_line(node: Node<'_>, content: &str) -> String {
    let text = &content[node.start_byte()..node.end_byte()];
    let line = text.lines().next().unwrap_or_default().trim();
    let line = line.strip_suffix('{').unwrap_or(line).trim_end();
    line.chars().take(LABEL_CHARS).collect()
}

/// A definition of the outline of a file (docs/index.md 4.3).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Definition {
    pub name: String,
    pub kind: String,
    pub label: String,
    /// The first and last lines, counted from 1, with the comments before it.
    pub lines: [u32; 2],
    /// The position in the outline of the definition around it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
}

/// The kind of a definition, by the kind of its node and the definition around it.
fn kind_of(node: &str, parent: Option<&str>) -> &'static str {
    let classy = matches!(
        parent,
        Some("class" | "struct" | "impl" | "trait" | "interface")
    );
    if node.contains("method") || node.contains("constructor") {
        "method"
    } else if node.contains("function") {
        if classy { "method" } else { "function" }
    } else if node.contains("class") || node.starts_with("record") {
        "class"
    } else if node.starts_with("struct") {
        "struct"
    } else if node.starts_with("enum") {
        "enum"
    } else if node.starts_with("union") {
        "union"
    } else if node.starts_with("interface") || node.starts_with("annotation_type") {
        "interface"
    } else if node.starts_with("trait") {
        "trait"
    } else if node == "impl_item" {
        "impl"
    } else if node.starts_with("macro") {
        "macro"
    } else if node == "type_declaration" {
        "type"
    } else {
        // mod_item, module, internal_module, namespace_definition
        "module"
    }
}

/// The name of what a node defines: its `name`, the type an `impl` is for, or the name in a C
/// declarator. The label when none is found.
fn name_of(node: Node<'_>, content: &str, label: &str) -> String {
    let text = |node: Node<'_>| content[node.start_byte()..node.end_byte()].to_owned();
    // An `impl` names the type it is for; a C function's `type` is what it returns.
    let field = if node.kind() == "impl_item" {
        "type"
    } else {
        "name"
    };
    if let Some(name) = node.child_by_field_name(field) {
        return text(name);
    }
    let mut declarator = node.child_by_field_name("declarator");
    while let Some(found) = declarator {
        match found.child_by_field_name("declarator") {
            Some(inner) => declarator = Some(inner),
            None => return text(found),
        }
    }
    let mut cursor = node.walk();
    let named = node
        .named_children(&mut cursor)
        .find_map(|child| child.child_by_field_name("name"));
    named.map_or_else(|| label.to_owned(), text)
}

/// The definitions of a file, in the order they start, each after the one around it. None when
/// the grammar does not load or the parser gives no tree.
pub(crate) fn outline(content: &str, grammar: Grammar) -> Option<Vec<Definition>> {
    let mut parser = Parser::new();
    parser.set_language(&grammar.language()).ok()?;
    let tree = parser.parse(content, None)?;
    let mut definitions = Vec::new();
    collect(tree.root_node(), grammar, content, None, &mut definitions);
    Some(definitions)
}

fn collect(
    node: Node<'_>,
    grammar: Grammar,
    content: &str,
    parent: Option<u32>,
    definitions: &mut Vec<Definition>,
) {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    for child in children {
        let Some((inner, label)) = defined(child, grammar, content) else {
            collect(child, grammar, content, parent, definitions);
            continue;
        };
        // The comments and attributes right before a definition belong to it, as in a chunk.
        let mut start = child.start_position().row;
        let mut previous = child.prev_named_sibling();
        while let Some(sibling) = previous.filter(|sibling| attaches(sibling.kind())) {
            start = sibling.start_position().row;
            previous = sibling.prev_named_sibling();
        }
        let end = child.end_position();
        let last = if end.column == 0 && end.row > child.start_position().row {
            end.row - 1
        } else {
            end.row
        };
        let around = parent.map(|index| definitions[index as usize].kind.as_str());
        let kind = kind_of(inner.kind(), around);
        definitions.push(Definition {
            name: name_of(inner, content, &label),
            kind: kind.to_owned(),
            label,
            lines: [start as u32 + 1, last as u32 + 1],
            parent,
        });
        let index = (definitions.len() - 1) as u32;
        collect(inner, grammar, content, Some(index), definitions);
    }
}

fn attaches(kind: &str) -> bool {
    kind.contains("comment") || matches!(kind, "attribute_item" | "inner_attribute_item")
}

/// The definitions both lists start with.
fn common(a: &[String], b: &[String]) -> Vec<String> {
    a.iter()
        .zip(b)
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.clone())
        .collect()
}

/// Splits `content` at its syntax units, of at most `max_chars` characters where the syntax
/// allows. None when the grammar does not load or the parser gives no tree.
pub(crate) fn chunk(
    content: &str,
    grammar: Grammar,
    max_chars: usize,
    nfkc: bool,
) -> Option<Vec<CodeChunk>> {
    if content.trim().is_empty() {
        return Some(Vec::new());
    }
    let mut parser = Parser::new();
    parser.set_language(&grammar.language()).ok()?;
    let tree = parser.parse(content, None)?;
    let rows = Rows::new(content);
    let mut splitter = Splitter {
        content,
        grammar,
        rows: &rows,
        max_chars: max_chars.max(1),
        units: Vec::new(),
    };
    splitter.children(tree.root_node(), &[], None);

    // A unit that starts on a row the unit before has reached is part of it, in the definitions
    // both are in.
    let mut units: Vec<Unit> = Vec::new();
    for unit in splitter.units {
        match units.last_mut() {
            Some(last) if unit.row <= last.end => {
                last.end = last.end.max(unit.end);
                last.definitions = common(&last.definitions, &unit.definitions);
            }
            _ => units.push(unit),
        }
    }
    match units.first_mut() {
        Some(first) => first.row = 0,
        None => units.push(Unit {
            row: 0,
            end: 0,
            definitions: Vec::new(),
        }),
    }
    // Neighbours join while they fit.
    let mut spans: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for (index, unit) in units.iter().enumerate() {
        let end = units.get(index + 1).map_or(rows.count(), |next| next.row);
        match spans.last_mut() {
            Some(last) if rows.chars(last.0, end) <= splitter.max_chars => {
                last.1 = end;
                last.2 = common(&last.2, &unit.definitions);
            }
            _ => spans.push((unit.row, end, unit.definitions.clone())),
        }
    }
    let normalizer = nfkc.then(ComposingNormalizerBorrowed::new_nfkc);
    Some(
        spans
            .into_iter()
            .filter_map(|(start, end, definitions)| {
                let (first, next) = (rows.byte(start), rows.byte(end));
                let text = &content[first..next];
                if text.trim().is_empty() {
                    return None;
                }
                Some(CodeChunk {
                    chunk: TextChunk {
                        heading: definitions.last().cloned().unwrap_or_default(),
                        range: LineRange {
                            start_line: start + 1,
                            end_line: rows.row_of(next - 1) + 1,
                        },
                        byte_range: ByteRange {
                            start: first,
                            end: next,
                        },
                        search_text: normalizer
                            .as_ref()
                            .map(|normalizer| normalizer.normalize(text).into_owned()),
                    },
                    definitions,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(content: &str, path: &str, max_chars: usize) -> Vec<CodeChunk> {
        chunk(content, Grammar::of(path).unwrap(), max_chars, false).unwrap()
    }

    fn texts<'a>(content: &'a str, chunks: &[CodeChunk]) -> Vec<&'a str> {
        chunks
            .iter()
            .map(|chunk| &content[chunk.chunk.byte_range.start..chunk.chunk.byte_range.end])
            .collect()
    }

    const RUST: &str = "use std::fmt;\n\n/// A chunker.\nstruct Chunker {\n    size: usize,\n}\n\nimpl Chunker {\n    /// The size.\n    fn size(&self) -> usize {\n        self.size\n    }\n\n    fn double(&self) -> usize {\n        self.size * 2\n    }\n}\n";

    #[test]
    fn splits_at_definitions_and_names_them() {
        let chunks = split(RUST, "src/chunk.rs", 60);
        let found = texts(RUST, &chunks);
        // The chunks cover the file in order, at line starts.
        assert_eq!(found.concat(), RUST);
        let size = chunks
            .iter()
            .find(|chunk| chunk.chunk.heading.starts_with("fn size"))
            .expect("a chunk for fn size");
        assert_eq!(
            size.definitions,
            ["impl Chunker", "fn size(&self) -> usize"]
        );
        // The doc comment belongs to the function after it.
        let text = &RUST[size.chunk.byte_range.start..size.chunk.byte_range.end];
        assert!(text.contains("/// The size."), "{text}");
        assert_eq!(
            size.chunk.range.start_line,
            RUST[..size.chunk.byte_range.start].matches('\n').count() + 1
        );
        // A small file is one chunk, outside every definition.
        let whole = split(RUST, "src/chunk.rs", 10_000);
        assert_eq!(whole.len(), 1);
        assert!(whole[0].definitions.is_empty());
        assert_eq!(whole[0].chunk.range.end_line, RUST.matches('\n').count());
    }

    #[test]
    fn reads_each_language() {
        let cases = [
            (
                "a.py",
                "import os\n\nclass Pump:\n    def check(self):\n        return 1\n\n    def stop(self):\n        return 2\n",
                "def check(self):",
            ),
            (
                "a.rb",
                "class Pump\n  def check\n    1\n  end\n\n  def stop\n    2\n  end\nend\n",
                "def check",
            ),
            (
                "a.php",
                "<?php\nclass Pump {\n    public function check() {\n        return 1;\n    }\n\n    public function stop() {\n        return 2;\n    }\n}\n",
                "public function check()",
            ),
            (
                "a.go",
                "package main\n\nfunc check() int {\n\treturn 1\n}\n\nfunc stop() int {\n\treturn 2\n}\n",
                "func check() int",
            ),
            (
                "a.java",
                "class Pump {\n    int check() {\n        return 1;\n    }\n\n    int stop() {\n        return 2;\n    }\n}\n",
                "int check()",
            ),
            (
                "a.c",
                "#include <stdio.h>\n\nint check(void) {\n    return 1;\n}\n\nint stop(void) {\n    return 2;\n}\n",
                "int check(void)",
            ),
            (
                "a.h",
                "namespace fmt {\ntemplate <typename T>\nint check(T t) {\n    return 1;\n}\n\nint stop() {\n    return 2;\n}\n}\n",
                "int check(T t)",
            ),
            (
                "a.ts",
                "export class Pump {\n  check(): number {\n    return 1;\n  }\n\n  stop(): number {\n    return 2;\n  }\n}\n",
                "check(): number",
            ),
            (
                "a.jsx",
                "function check() {\n  return <a>1</a>;\n}\n\nfunction stop() {\n  return 2;\n}\n",
                "function check()",
            ),
        ];
        for (path, content, label) in cases {
            // Small enough that each method is a chunk of its own, not joined to its class line.
            let chunks = split(content, path, 25);
            assert_eq!(texts(content, &chunks).concat(), content, "{path}");
            assert!(
                chunks
                    .iter()
                    .any(|chunk| chunk.definitions.last().map(String::as_str) == Some(label)),
                "{path}: {:?}",
                chunks
                    .iter()
                    .map(|chunk| &chunk.definitions)
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(Grammar::of("README.md"), None);
        assert_eq!(Grammar::of("include/fmt/core.H"), Some(Grammar::Cpp));
    }

    // docs/code.md 4: the outline of src/pump.rs.
    #[test]
    fn outlines_definitions_with_their_comments_and_parents() {
        let pump = "pub struct Pump;\n\nimpl Pump {\n    /// Checks it.\n    pub fn check(&self) -> bool {\n        true\n    }\n}\n";
        let found = outline(pump, Grammar::Rust).unwrap();
        let brief: Vec<_> = found
            .iter()
            .map(|d| {
                (
                    d.name.as_str(),
                    d.kind.as_str(),
                    d.label.as_str(),
                    d.lines,
                    d.parent,
                )
            })
            .collect();
        assert_eq!(
            brief,
            [
                ("Pump", "struct", "pub struct Pump;", [1, 1], None),
                ("Pump", "impl", "impl Pump", [3, 8], None),
                (
                    "check",
                    "method",
                    "pub fn check(&self) -> bool",
                    [4, 7],
                    Some(1)
                ),
            ]
        );
        let names = |path: &str, content: &str| -> Vec<(String, String)> {
            outline(content, Grammar::of(path).unwrap())
                .unwrap()
                .into_iter()
                .map(|d| (d.kind, d.name))
                .collect()
        };
        assert_eq!(
            names(
                "a.py",
                "class Pump:\n    @staticmethod\n    def check():\n        return 1\n"
            ),
            [
                ("class".into(), "Pump".into()),
                ("method".into(), "check".into())
            ]
        );
        assert_eq!(
            names(
                "a.c",
                "int *check(void) {\n    return 0;\n}\nstruct point *p;\n"
            ),
            [("function".into(), "check".into())]
        );
        assert_eq!(
            names(
                "a.ts",
                "export class Pump {\n  check(): number {\n    return 1;\n  }\n}\n"
            ),
            [
                ("class".into(), "Pump".into()),
                ("method".into(), "check".into())
            ]
        );
        assert_eq!(
            names(
                "a.go",
                "package main\n\ntype Pump struct{}\n\nfunc (p Pump) Check() {}\n"
            ),
            [
                ("type".into(), "Pump".into()),
                ("method".into(), "Check".into())
            ]
        );
    }

    #[test]
    fn splits_a_long_node_by_lines_and_keeps_empty_files_empty() {
        let lines: String = (0..30).map(|n| format!("    \"line {n}\",\n")).collect();
        let content = format!("const ITEMS: [&str; 30] = [\n{lines}];\n");
        let chunks = split(&content, "a.rs", 100);
        assert!(chunks.len() > 2);
        assert_eq!(texts(&content, &chunks).concat(), content);
        assert!(split("\n\n", "a.rs", 100).is_empty());
        // A file the parser cannot read is still split, at the nodes it found.
        let broken = "fn ok() {}\n\nfn broken( {\n";
        assert_eq!(texts(broken, &split(broken, "a.rs", 12)).concat(), broken);
    }
}
