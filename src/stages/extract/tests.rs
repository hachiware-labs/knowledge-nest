use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::loaders::{Prepared, builtin};
use super::plan::{Extract, build};
use super::{Document, Loader};
use crate::framework::engine::{Engine, RunOptions, RunReport};
use crate::framework::runlog::Outcome;
use crate::framework::snapshots::read_list;
use crate::framework::storage::{Storage, StorageConfig};
use crate::framework::{ObjectId, StepId};

fn loaders(project: &Path) -> Vec<Arc<dyn Loader>> {
    builtin(Prepared {
        project: project.to_string_lossy().into_owned(),
        oar_ocr_version: "test".into(),
        lighton_model: "test".into(),
        ..Prepared::default()
    })
}

fn steps(entries: &[(&str, Value)]) -> Vec<(String, Value)> {
    entries
        .iter()
        .map(|(name, args)| ((*name).to_owned(), args.clone()))
        .collect()
}

fn write(project: &Path, path: &str, bytes: &[u8]) {
    let path = project.join("docs").join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn documents(storage: &Storage, report: &RunReport, extract: &Extract) -> Vec<Document> {
    let output = &report.steps[extract.collect].output;
    read_list(storage.objects.as_ref(), &output.list)
        .unwrap()
        .into_iter()
        .map(|id| {
            let bytes = storage.objects.get(&ObjectId(id)).unwrap().unwrap();
            serde_json::from_slice(&bytes).unwrap()
        })
        .collect()
}

fn failures(storage: &Storage, report: &RunReport) -> BTreeMap<String, String> {
    report
        .steps
        .iter()
        .flat_map(|step| storage.runs.failures(step.step).unwrap())
        .map(|failure| (failure.name, failure.code))
        .collect()
}

fn counts(storage: &Storage, step: StepId) -> Value {
    storage.runs.step(step).unwrap().unwrap().ended.unwrap().counts
}

#[test]
fn reads_routes_records_and_reuses() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "a.md", "# A\n本文".as_bytes());
    write(
        root,
        "b.html",
        b"<html><body><nav>menu</nav><main><p>B</p></main></body></html>",
    );
    write(root, "c.pdf", b"not a pdf");
    write(root, "notes/x.log", b"x");
    write(root, "skip.bin", b"\0");
    write(root, ".hidden/y.md", b"y");
    let config = steps(&[
        ("source.filesystem", json!({ "path": "./docs", "exclude": [] })),
        ("loader.text", json!({ "match": ["notes/**"] })),
        ("loader.auto", json!({ "unsupported": "skip", "ocr": "none" })),
    ]);
    let extract = build(&config, root, loaders(root), false).unwrap();
    // The written loader.text takes its default rule too; auto adds html, pdf and docling.
    let labels: Vec<&str> = extract
        .loaders
        .iter()
        .map(|instance| instance.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "loader.text#1",
            "loader.html.scraper#2",
            "loader.pdf.pdf_oxide#3",
            "loader.document.docling#4"
        ]
    );
    let storage = Storage::open(&StorageConfig::default(), root).unwrap();
    let engine = Engine::new(&storage, extract.modules.clone(), extract.types.clone());

    let first = engine.run(&extract.plan, RunOptions::new("source")).unwrap();
    let read = documents(&storage, &first, &extract);
    let paths: Vec<&str> = read.iter().map(|document| document.path.as_str()).collect();
    assert_eq!(paths, ["a.md", "notes/x.log", "b.html"]);
    assert_eq!(read[0].content.format, "markdown");
    assert_eq!(read[0].content.text, "# A\n本文");
    assert_eq!(read[2].content.text, "B");
    // Unread files are only in the run log.
    assert_eq!(
        failures(&storage, &first),
        BTreeMap::from([
            ("docs:c.pdf".to_owned(), "LOAD_FAILED".to_owned()),
            ("docs:skip.bin".to_owned(), "UNSUPPORTED".to_owned()),
        ])
    );

    // Nothing changed: every step but the scan is taken whole.
    let second = engine.run(&extract.plan, RunOptions::new("source")).unwrap();
    assert_eq!(second.steps[0].outcome, Outcome::Unchanged);
    assert!(
        second.steps[1..]
            .iter()
            .all(|step| step.outcome == Outcome::Reused)
    );
    assert_eq!(
        second.steps[extract.collect].output.id,
        first.steps[extract.collect].output.id
    );

    // One file changed: only its loader runs, and only that file is read again.
    write(root, "a.md", "# A\n新しい本文".as_bytes());
    let third = engine.run(&extract.plan, RunOptions::new("source")).unwrap();
    let text = &third.steps[extract.loaders[0].step];
    assert_eq!(text.outcome, Outcome::Created);
    assert_eq!(counts(&storage, text.step)["read"], 1);
    assert_eq!(counts(&storage, text.step)["reused"], 1);
    let html = &third.steps[extract.loaders[1].step];
    assert_eq!(html.outcome, Outcome::Reused);
    let read = documents(&storage, &third, &extract);
    assert_eq!(read[0].content.text, "# A\n新しい本文");
}

#[test]
fn written_rules_come_before_default_rules() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "plain.md", b"plain");
    write(root, "raw/page.md", b"<main><p>raw</p></main>");
    let config = steps(&[
        ("source.filesystem", json!({ "path": "./docs" })),
        ("loader.text", json!({})),
        ("loader.html.scraper", json!({ "match": ["raw/*.md"] })),
    ]);
    let extract = build(&config, root, loaders(root), false).unwrap();
    let storage = Storage::open(&StorageConfig::default(), root).unwrap();
    let engine = Engine::new(&storage, extract.modules.clone(), extract.types.clone());
    let report = engine.run(&extract.plan, RunOptions::new("source")).unwrap();
    let read = documents(&storage, &report, &extract);
    let texts: Vec<(&str, &str)> = read
        .iter()
        .map(|document| (document.path.as_str(), document.content.text.as_str()))
        .collect();
    assert_eq!(texts, [("plain.md", "plain"), ("raw/page.md", "raw")]);
}

#[test]
fn unrouted_files_stop_the_run_unless_skipped() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(root, "a.md", b"a");
    write(root, "b.bin", b"b");
    let config = steps(&[
        ("source.filesystem", json!({ "path": "./docs" })),
        ("loader.auto", json!({ "unsupported": "error" })),
    ]);
    let storage = Storage::open(&StorageConfig::default(), root).unwrap();
    let extract = build(&config, root, loaders(root), false).unwrap();
    let engine = Engine::new(&storage, extract.modules.clone(), extract.types.clone());
    let error = engine
        .run(&extract.plan, RunOptions::new("source"))
        .unwrap_err();
    assert_eq!(error.code, "UNSUPPORTED");
    assert!(error.message.contains("docs:b.bin"), "{}", error.message);

    let extract = build(&config, root, loaders(root), true).unwrap();
    let engine = Engine::new(&storage, extract.modules.clone(), extract.types.clone());
    let report = engine.run(&extract.plan, RunOptions::new("source")).unwrap();
    assert_eq!(report.steps[extract.collect].output.count, 1);
}

#[test]
fn refuses_former_names_and_loaders_without_rules() {
    let root = Path::new(".");
    let error = |entries: &[(&str, Value)]| {
        build(&steps(entries), root, loaders(root), false)
            .err()
            .unwrap()
    };
    let source = ("source.filesystem", json!({ "path": "./docs" }));
    assert_eq!(
        error(&[source.clone(), ("loader.pdf", json!({}))]),
        "loader.pdf is a former name. Use loader.pdf.pdf_oxide."
    );
    assert!(error(&[source.clone(), ("loader.command", json!({ "command": ["x"] }))]).contains("needs match"));
    assert!(error(&[source.clone(), ("loader.text", json!({ "depth": 2 }))]).contains("no arguments"));
    assert!(error(&[("loader.text", json!({}))]).contains("no source.filesystem"));
}
