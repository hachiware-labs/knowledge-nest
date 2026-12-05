//! The loaders of docs/extract.md, section 7. Each wraps the reader of one library; the
//! library's version is part of the loader's version, so upgrading it reads the files again.

use std::path::Path;
use std::sync::Arc;

use serde_json::Value;

use super::{Content, Document, FileEntry, Loader};
use crate::Cancellation;
use crate::command_parser::{CommandRoute, Slots};
use crate::config_value::ConfigValue;
use crate::lighton::Lighton;
use crate::ocr::PdfPages;
use crate::source_files::{ReadFailure, read_source_file};

const MIB: u64 = 1024 * 1024;
/// Text files are read whole, up to this size.
const TEXT_LIMIT: u64 = MIB;
/// Files that are converted are read up to this size.
const CONVERTED_LIMIT: u64 = 16 * MIB;
/// The extensions OCR loaders read by default: the images the `image` crate decodes here.
const IMAGES: &[&str] = &[".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif"];

fn read(local: &Path, limit: u64) -> Result<Vec<u8>, String> {
    read_source_file(local, limit)
        .map(|file| file.bytes)
        .map_err(|failure| match failure {
            ReadFailure::TooLarge => format!("The file exceeds {} MiB", limit / MIB),
            ReadFailure::Changed => "The file changed while it was read".into(),
            ReadFailure::NotFile => "Expected a regular file".into(),
            ReadFailure::Io(message) => message,
        })
}

/// A document from the `{ content, format, locations? }` the readers return.
fn document(file: &FileEntry, parsed: &ConfigValue) -> Result<Document, String> {
    let text = parsed
        .get("content")
        .and_then(ConfigValue::as_str)
        .ok_or("The reader returned no text")?;
    if text.len() as u64 > TEXT_LIMIT {
        return Err("The text read exceeds 1 MiB".into());
    }
    let format = parsed
        .get("format")
        .and_then(ConfigValue::as_str)
        .unwrap_or("text");
    let locations = parsed
        .get("locations")
        .filter(|value| **value != ConfigValue::Null)
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| error.to_string())?;
    Ok(Document {
        source: file.source.clone(),
        path: file.path.clone(),
        content: Content {
            format: format.to_owned(),
            text: text.to_owned(),
            locations,
        },
    })
}

fn file_name(file: &FileEntry) -> &str {
    file.path.rsplit('/').next().unwrap_or(&file.path)
}

/// `loader.text`: UTF-8 text and Markdown, read here.
pub struct Text;

impl Loader for Text {
    fn name(&self) -> &str {
        "loader.text"
    }

    fn version(&self) -> &str {
        "1"
    }

    fn default_extensions(&self) -> &[&'static str] {
        &[".txt", ".md", ".markdown"]
    }

    fn load(&self, file: &FileEntry, local: &Path, _args: &Value) -> Result<Vec<Document>, String> {
        let bytes = read(local, TEXT_LIMIT)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "The file is not valid UTF-8".to_owned())?;
        let lower = file.path.to_lowercase();
        let format = if lower.ends_with(".md") || lower.ends_with(".markdown") {
            "markdown"
        } else {
            "text"
        };
        Ok(vec![Document {
            source: file.source.clone(),
            path: file.path.clone(),
            content: Content {
                format: format.into(),
                text: text.to_owned(),
                locations: None,
            },
        }])
    }
}

/// `loader.html.scraper`: the main content of HTML pages, with scraper.
pub struct Html;

impl Loader for Html {
    fn name(&self) -> &str {
        "loader.html.scraper"
    }

    fn version(&self) -> &str {
        "1+scraper-0.27"
    }

    fn default_extensions(&self) -> &[&'static str] {
        &[".html", ".htm"]
    }

    fn load(&self, file: &FileEntry, local: &Path, _args: &Value) -> Result<Vec<Document>, String> {
        let bytes = read(local, CONVERTED_LIMIT)?;
        Ok(vec![document(file, &crate::html_text::parse(&bytes)?)?])
    }
}

/// `loader.pdf.pdf_oxide`: the text layer of PDFs, with pdf_oxide.
pub struct Pdf {
    version: String,
}

impl Default for Pdf {
    fn default() -> Self {
        Pdf {
            version: format!("1+pdf_oxide-{}", crate::pdf_text::VERSION),
        }
    }
}

impl Loader for Pdf {
    fn name(&self) -> &str {
        "loader.pdf.pdf_oxide"
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn default_extensions(&self) -> &[&'static str] {
        &[".pdf"]
    }

    fn load(&self, file: &FileEntry, local: &Path, _args: &Value) -> Result<Vec<Document>, String> {
        let bytes = read(local, CONVERTED_LIMIT)?;
        Ok(vec![document(
            file,
            &crate::pdf_text::parse(&bytes, &|| true)?,
        )?])
    }
}

/// `loader.document.docling`: Office, legacy Office, ODF, EPUB and RTF documents, with docling.
/// PDFs and images need docling's `pdf` feature and models, which this build does not have.
pub struct Docling;

impl Loader for Docling {
    fn name(&self) -> &str {
        "loader.document.docling"
    }

    fn version(&self) -> &str {
        "1+docling-2.67.1"
    }

    fn default_extensions(&self) -> &[&'static str] {
        &[
            ".docx", ".xlsx", ".pptx", ".doc", ".xls", ".ppt", ".odt", ".ods", ".odp", ".epub",
            ".rtf",
        ]
    }

    fn load(&self, file: &FileEntry, local: &Path, _args: &Value) -> Result<Vec<Document>, String> {
        let bytes = read(local, CONVERTED_LIMIT)?;
        Ok(vec![document(
            file,
            &crate::office::parse(&bytes, file_name(file))?,
        )?])
    }
}

/// `loader.ocr.oar_ocr`: images, and every page of PDFs, recognized with oar-ocr on the CPU.
pub struct OarOcr {
    /// The folder `nest add ocr` prepared, when it is there.
    pub home: Option<String>,
    /// The version of oar-ocr and its models.
    tool: String,
    version: String,
}

impl OarOcr {
    pub fn new(home: Option<String>, tool: &str) -> Self {
        OarOcr {
            home,
            tool: tool.to_owned(),
            version: format!("1+oar-ocr-{tool}"),
        }
    }
}

impl Loader for OarOcr {
    fn name(&self) -> &str {
        "loader.ocr.oar_ocr"
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn default_extensions(&self) -> &[&'static str] {
        IMAGES
    }

    fn in_auto(&self) -> bool {
        false
    }

    fn load(&self, file: &FileEntry, local: &Path, _args: &Value) -> Result<Vec<Document>, String> {
        let home = self
            .home
            .as_deref()
            .ok_or("oar-ocr is not prepared. Run nest add ocr.")?;
        let bytes = read(local, CONVERTED_LIMIT)?;
        let parsed = crate::ocr::parse(
            home,
            &self.tool,
            &bytes,
            PdfPages::All,
            &|| true,
        )?;
        Ok(vec![document(file, &parsed)?])
    }
}

/// `loader.ocr.lightonocr`: images, and every page of PDFs, recognized with LightOnOCR.
pub struct LightOnOcr {
    /// The runtime `nest add ocr` prepared, when it is there.
    pub runtime: Option<Lighton>,
    version: String,
}

impl LightOnOcr {
    pub fn new(runtime: Option<Lighton>, model: &str) -> Self {
        LightOnOcr {
            runtime,
            version: format!("1+{model}"),
        }
    }
}

impl Loader for LightOnOcr {
    fn name(&self) -> &str {
        "loader.ocr.lightonocr"
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn default_extensions(&self) -> &[&'static str] {
        IMAGES
    }

    fn in_auto(&self) -> bool {
        false
    }

    fn load(&self, file: &FileEntry, local: &Path, _args: &Value) -> Result<Vec<Document>, String> {
        let bytes = read(local, CONVERTED_LIMIT)?;
        let parsed =
            crate::lighton::parse(self.runtime.as_ref(), &bytes, PdfPages::All, &|| true)?;
        Ok(vec![document(file, &parsed)?])
    }
}

/// `loader.command`: files read by an external command. It has no default rule.
pub struct Command {
    /// Where the command runs: the project root.
    pub root: String,
    slots: Slots,
}

impl Command {
    pub fn new(root: String) -> Self {
        Command {
            root,
            slots: Slots::default(),
        }
    }

    fn route(&self, args: &Value) -> Result<CommandRoute, String> {
        let value: ConfigValue = serde_json::from_value(serde_json::json!({
            "module": self.name(),
            "args": args,
        }))
        .map_err(|error| error.to_string())?;
        CommandRoute::from_value(&value).ok_or_else(|| "loader.command needs command".to_owned())
    }
}

/// The version `prepare` found, kept with the arguments.
const RESOLVED_VERSION: &str = "resolved_version";

impl Loader for Command {
    fn name(&self) -> &str {
        "loader.command"
    }

    fn version(&self) -> &str {
        "1"
    }

    fn default_extensions(&self) -> &[&'static str] {
        &[]
    }

    fn in_auto(&self) -> bool {
        false
    }

    /// Runs `version_command` once, so a new version of the command reads the files again.
    fn prepare(&self, args: &Value) -> Result<Value, String> {
        let route = self.route(args)?;
        let version =
            crate::command_parser::command_version(&route, &self.root, &Cancellation::default())?;
        let mut args = args.clone();
        if let (Value::Object(entries), Some(version)) = (&mut args, version) {
            entries.insert(RESOLVED_VERSION.into(), Value::String(version));
        }
        Ok(args)
    }

    fn load(&self, file: &FileEntry, local: &Path, args: &Value) -> Result<Vec<Document>, String> {
        let route = self.route(args)?;
        let version = args.get(RESOLVED_VERSION).and_then(Value::as_str);
        let bytes = read(local, CONVERTED_LIMIT)?;
        let parsed = crate::command_parser::parse(
            &route,
            &bytes,
            file_name(file),
            &self.root,
            version,
            &self.slots,
            &Cancellation::default(),
        )?;
        Ok(vec![document(file, &parsed)?])
    }
}

/// What the loaders need from this machine.
#[derive(Default)]
pub struct Prepared {
    pub project: String,
    pub oar_ocr_home: Option<String>,
    pub oar_ocr_version: String,
    pub lighton: Option<Lighton>,
    pub lighton_model: String,
}

/// The built-in loaders, in the order `loader.auto` takes their default rules.
pub fn builtin(prepared: Prepared) -> Vec<Arc<dyn Loader>> {
    vec![
        Arc::new(Text),
        Arc::new(Html),
        Arc::new(Pdf::default()),
        Arc::new(Docling),
        Arc::new(OarOcr::new(
            prepared.oar_ocr_home,
            &prepared.oar_ocr_version,
        )),
        Arc::new(LightOnOcr::new(prepared.lighton, &prepared.lighton_model)),
        Arc::new(Command::new(prepared.project)),
    ]
}
