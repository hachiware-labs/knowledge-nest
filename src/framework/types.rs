//! Types of snapshots (docs/framework.md, 6): a name, the version of the content's shape, and
//! type arguments for what decides the content's meaning and what it can be combined with.
//! `Open` (`?`) is an argument only running decides; it appears in planned types alone.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Type {
    pub name: String,
    pub version: u32,
    pub args: Vec<Arg>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Arg {
    Symbol(String),
    Int(i64),
    Type(Type),
    Types(Vec<Type>),
    Open,
}

impl Type {
    pub fn new(name: &str, version: u32, args: Vec<Arg>) -> Self {
        Type {
            name: name.to_owned(),
            version,
            args,
        }
    }

    /// Whether no argument, however deep, is `Open`.
    pub fn is_concrete(&self) -> bool {
        self.args.iter().all(|arg| match arg {
            Arg::Open => false,
            Arg::Type(ty) => ty.is_concrete(),
            Arg::Types(types) => types.iter().all(Type::is_concrete),
            Arg::Symbol(_) | Arg::Int(_) => true,
        })
    }

    /// Whether this type agrees with `planned`: the same where the plan decided, anything where
    /// it did not. This type may still have open arguments of its own.
    pub fn fits(&self, planned: &Type) -> bool {
        self.name == planned.name
            && self.version == planned.version
            && self.args.len() == planned.args.len()
            && self
                .args
                .iter()
                .zip(&planned.args)
                .all(|(actual, planned)| match (actual, planned) {
                    (_, Arg::Open) => true,
                    (Arg::Type(actual), Arg::Type(planned)) => actual.fits(planned),
                    (Arg::Types(actual), Arg::Types(planned)) => {
                        actual.len() == planned.len()
                            && actual
                                .iter()
                                .zip(planned)
                                .all(|(actual, planned)| actual.fits(planned))
                    }
                    (actual, planned) => actual == planned,
                })
    }

    /// Whether this concrete type is `planned` with its open arguments filled in.
    pub fn fills(&self, planned: &Type) -> bool {
        self.is_concrete() && self.fits(planned)
    }

    /// The canonical text, as stored: `VectorIndex@1<text,bge-m3,1024,cosine>`.
    pub fn canonical(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, true);
        out
    }

    /// Reads the canonical text.
    pub fn parse(text: &str) -> Result<Type, TypeError> {
        let mut parser = Parser { text, at: 0 };
        let ty = parser.ty()?;
        if parser.at != text.len() {
            return Err(parser.fail("text after the type"));
        }
        Ok(ty)
    }

    fn write(&self, out: &mut String, canonical: bool) {
        out.push_str(&self.name);
        if canonical {
            out.push('@');
            out.push_str(&self.version.to_string());
        }
        if self.args.is_empty() {
            return;
        }
        let separator = if canonical { "," } else { ", " };
        out.push('<');
        for (index, arg) in self.args.iter().enumerate() {
            if index > 0 {
                out.push_str(separator);
            }
            match arg {
                Arg::Open => out.push('?'),
                Arg::Int(value) => out.push_str(&value.to_string()),
                Arg::Symbol(symbol) => write_symbol(symbol, out),
                Arg::Type(ty) => ty.write(out, canonical),
                Arg::Types(types) => {
                    out.push('[');
                    for (index, ty) in types.iter().enumerate() {
                        if index > 0 {
                            out.push_str(separator);
                        }
                        ty.write(out, canonical);
                    }
                    out.push(']');
                }
            }
        }
        out.push('>');
    }
}

/// For people: no version, a space after each comma (`VectorIndex<text, bge-m3, 1024, cosine>`).
impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        self.write(&mut out, false);
        f.write_str(&out)
    }
}

fn bare_symbol_char(char: char) -> bool {
    char.is_ascii_alphanumeric() || matches!(char, '_' | '.' | ':' | '/' | '+' | '-')
}

fn write_symbol(symbol: &str, out: &mut String) {
    let bare = !symbol.is_empty()
        && symbol.chars().all(bare_symbol_char)
        && symbol.parse::<i64>().is_err();
    if bare {
        out.push_str(symbol);
    } else {
        out.push_str(&serde_json::Value::String(symbol.to_owned()).to_string());
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn fail(&self, what: &str) -> TypeError {
        TypeError::Syntax(format!("{what} at {} in {:?}", self.at, self.text))
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn eat(&mut self, char: char) -> bool {
        if self.peek() == Some(char) {
            self.at += char.len_utf8();
            true
        } else {
            false
        }
    }

    fn take_while(&mut self, keep: impl Fn(char) -> bool) -> &str {
        let start = self.at;
        while let Some(char) = self.peek() {
            if !keep(char) {
                break;
            }
            self.at += char.len_utf8();
        }
        &self.text[start..self.at]
    }

    fn ty(&mut self) -> Result<Type, TypeError> {
        let name = self
            .take_while(|char| char.is_ascii_alphanumeric() || char == '_')
            .to_owned();
        if !name.starts_with(|char: char| char.is_ascii_alphabetic()) {
            return Err(self.fail("a type name"));
        }
        if !self.eat('@') {
            return Err(self.fail("@ and a version"));
        }
        let version = self
            .take_while(|char| char.is_ascii_digit())
            .parse()
            .map_err(|_| self.fail("a version"))?;
        let mut args = Vec::new();
        if self.eat('<') {
            loop {
                args.push(self.arg()?);
                if self.eat('>') {
                    break;
                }
                if !self.eat(',') {
                    return Err(self.fail(", or >"));
                }
            }
        }
        Ok(Type {
            name,
            version,
            args,
        })
    }

    fn arg(&mut self) -> Result<Arg, TypeError> {
        match self.peek() {
            Some('?') => {
                self.at += 1;
                Ok(Arg::Open)
            }
            Some('[') => {
                self.at += 1;
                let mut types = Vec::new();
                if self.eat(']') {
                    return Ok(Arg::Types(types));
                }
                loop {
                    types.push(self.ty()?);
                    if self.eat(']') {
                        return Ok(Arg::Types(types));
                    }
                    if !self.eat(',') {
                        return Err(self.fail(", or ]"));
                    }
                }
            }
            Some('"') => {
                let rest = &self.text[self.at..];
                let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<String>();
                let symbol = match stream.next() {
                    Some(Ok(symbol)) => symbol,
                    _ => return Err(self.fail("a quoted symbol")),
                };
                self.at += stream.byte_offset();
                Ok(Arg::Symbol(symbol))
            }
            Some(_) => {
                let start = self.at;
                let word = self.take_while(bare_symbol_char).to_owned();
                if word.is_empty() {
                    return Err(self.fail("an argument"));
                }
                if self.peek() == Some('@') {
                    self.at = start;
                    return Ok(Arg::Type(self.ty()?));
                }
                Ok(match word.parse::<i64>() {
                    Ok(value) => Arg::Int(value),
                    Err(_) => Arg::Symbol(word),
                })
            }
            None => Err(self.fail("an argument")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    Symbol,
    Int,
    Type,
    Types,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamDef {
    pub name: String,
    pub kind: ParamKind,
}

impl ParamDef {
    pub fn new(name: &str, kind: ParamKind) -> Self {
        ParamDef {
            name: name.to_owned(),
            kind,
        }
    }
}

/// What the items of a snapshot's list are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemShape {
    /// Objects of the object store.
    Objects,
    /// Other snapshots (a bundle).
    Snapshots,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDef {
    pub name: String,
    /// The shape the content has now.
    pub version: u32,
    /// Older shapes that can still be read.
    pub reads: Vec<u32>,
    pub params: Vec<ParamDef>,
    pub items: ItemShape,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeError {
    Syntax(String),
    Unknown(String),
    Unreadable { name: String, version: u32 },
    Arguments(String),
    Open(String),
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypeError::Syntax(message) => write!(f, "not a type: {message}"),
            TypeError::Unknown(name) => write!(f, "no type is named {name}"),
            TypeError::Unreadable { name, version } => {
                write!(
                    f,
                    "version {version} of {name} cannot be read by this program"
                )
            }
            TypeError::Arguments(message) => f.write_str(message),
            TypeError::Open(ty) => write!(f, "{ty} has an argument still to be decided"),
        }
    }
}

impl std::error::Error for TypeError {}

/// The types the program knows.
#[derive(Debug, Clone, Default)]
pub struct TypeRegistry {
    defs: BTreeMap<String, TypeDef>,
}

impl TypeRegistry {
    pub fn new() -> Self {
        TypeRegistry::default()
    }

    pub fn register(&mut self, def: TypeDef) {
        self.defs.insert(def.name.clone(), def);
    }

    pub fn get(&self, name: &str) -> Option<&TypeDef> {
        self.defs.get(name)
    }

    pub fn defs(&self) -> impl Iterator<Item = &TypeDef> {
        self.defs.values()
    }

    /// Checks the name, the version and the kinds of the arguments, nested types too.
    /// `allow_open` lets arguments be `Open`, as in a planned type.
    pub fn check(&self, ty: &Type, allow_open: bool) -> Result<&TypeDef, TypeError> {
        let def = self
            .get(&ty.name)
            .ok_or_else(|| TypeError::Unknown(ty.name.clone()))?;
        if ty.version != def.version && !def.reads.contains(&ty.version) {
            return Err(TypeError::Unreadable {
                name: ty.name.clone(),
                version: ty.version,
            });
        }
        if ty.args.len() != def.params.len() {
            return Err(TypeError::Arguments(format!(
                "{} takes {} arguments, not {}",
                ty.name,
                def.params.len(),
                ty.args.len()
            )));
        }
        for (arg, param) in ty.args.iter().zip(&def.params) {
            let fits = match (arg, param.kind) {
                (Arg::Open, _) => {
                    if !allow_open {
                        return Err(TypeError::Open(ty.to_string()));
                    }
                    true
                }
                (Arg::Symbol(_), ParamKind::Symbol) | (Arg::Int(_), ParamKind::Int) => true,
                (Arg::Type(inner), ParamKind::Type) => {
                    self.check(inner, allow_open)?;
                    true
                }
                (Arg::Types(inner), ParamKind::Types) => {
                    for inner in inner {
                        self.check(inner, allow_open)?;
                    }
                    true
                }
                _ => false,
            };
            if !fits {
                return Err(TypeError::Arguments(format!(
                    "the argument {} of {} must be {:?}",
                    param.name, ty.name, param.kind
                )));
            }
        }
        Ok(def)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vector(model: &str, dims: Arg) -> Type {
        Type::new(
            "VectorIndex",
            1,
            vec![
                Arg::Symbol("text".into()),
                Arg::Symbol(model.into()),
                dims,
                Arg::Symbol("cosine".into()),
            ],
        )
    }

    #[test]
    fn writes_and_reads_the_canonical_text() {
        let ty = vector("ollama:bge-m3", Arg::Int(1024));
        assert_eq!(
            ty.canonical(),
            "VectorIndex@1<text,ollama:bge-m3,1024,cosine>"
        );
        assert_eq!(
            ty.to_string(),
            "VectorIndex<text, ollama:bge-m3, 1024, cosine>"
        );
        assert_eq!(Type::parse(&ty.canonical()).unwrap(), ty);

        let odd = Type::new(
            "Bundle",
            2,
            vec![
                Arg::Symbol("1024".into()),
                Arg::Symbol("has space, <comma>".into()),
                Arg::Open,
                Arg::Types(vec![Type::new("Files", 1, vec![]), ty.clone()]),
                Arg::Type(Type::new("Chunks", 1, vec![Arg::Symbol("text".into())])),
                Arg::Types(vec![]),
            ],
        );
        let text = odd.canonical();
        assert_eq!(
            text,
            "Bundle@2<\"1024\",\"has space, <comma>\",?,[Files@1,VectorIndex@1<text,ollama:bge-m3,1024,cosine>],Chunks@1<text>,[]>"
        );
        assert_eq!(Type::parse(&text).unwrap(), odd);
    }

    #[test]
    fn refuses_text_that_is_not_a_type() {
        for text in [
            "",
            "Files",
            "Files@",
            "Files@1<",
            "Files@1<a",
            "Files@1<a>x",
            "1Files@1",
        ] {
            assert!(Type::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn fills_the_open_arguments_of_a_plan() {
        let planned = vector("bge-m3", Arg::Open);
        assert!(!planned.is_concrete());
        let actual = vector("bge-m3", Arg::Int(1024));
        assert!(actual.is_concrete());
        assert!(actual.fills(&planned));
        assert!(!vector("e5", Arg::Int(1024)).fills(&planned));
        assert!(!planned.fills(&planned));
    }

    #[test]
    fn checks_types_against_their_definitions() {
        let mut registry = TypeRegistry::new();
        registry.register(TypeDef {
            name: "VectorIndex".into(),
            version: 2,
            reads: vec![1],
            params: ["modality", "model", "dims", "metric"]
                .iter()
                .map(|&name| {
                    ParamDef::new(
                        name,
                        if name == "dims" {
                            ParamKind::Int
                        } else {
                            ParamKind::Symbol
                        },
                    )
                })
                .collect(),
            items: ItemShape::Objects,
            description: String::new(),
        });
        assert!(registry.check(&vector("m", Arg::Int(8)), false).is_ok());
        assert!(matches!(
            registry.check(&vector("m", Arg::Open), false),
            Err(TypeError::Open(_))
        ));
        assert!(registry.check(&vector("m", Arg::Open), true).is_ok());
        assert!(matches!(
            registry.check(&vector("m", Arg::Symbol("x".into())), false),
            Err(TypeError::Arguments(_))
        ));
        let mut old = vector("m", Arg::Int(8));
        old.version = 0;
        assert!(matches!(
            registry.check(&old, false),
            Err(TypeError::Unreadable { .. })
        ));
        assert!(matches!(
            registry.check(&Type::new("Nothing", 1, vec![]), false),
            Err(TypeError::Unknown(_))
        ));
    }
}
