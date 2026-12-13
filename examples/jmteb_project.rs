//! Writes a JMTEB retrieval task as the documents and the evaluation data of a project made by
//! `nest init`, so that `nest eval` and `nest optimize` measure the build of that project on the
//! task (docs/eval.md 12.2).
//!
//! ```sh
//! cargo run --release --example jmteb_project -- MultiLongDocRetrieval dev target/bench/mldr
//! cd target/bench/mldr
//! nest init rag . --no-llm --no-embedding     # then write the configuration to measure
//! nest build
//! nest eval-data import MultiLongDocRetrieval-dev.jsonl
//! nest eval-data use <the id it printed>
//! nest eval
//! ```
//!
//! Each document becomes `docs/<position>.txt` (`000042.txt`), as the JMTEB tool of this
//! repository writes them, and its text is the title and the text joined as MTEB joins them. Each
//! judged query becomes a case whose evidence is the whole of each relevant document: no quote,
//! so any excerpt of the document reaches it, and its rank is counted among documents, as JMTEB
//! ranks. Relevance above 1 counts as 1. The split of a case is the split of the task, so the
//! dev queries of MLDR tune an optimization and the test queries of JaGovFaqs are measured once.
//!
//! The ranks reach ten documents only when the search returns enough chunks: give the retrieval
//! modules `top_k: 100`, as `tools/jmteb` does.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use jmteb_rust::{Loader, get_task};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [task, split, project] = args.as_slice() else {
        return Err("usage: jmteb_project <task> <split> <project folder>".into());
    };
    let task = get_task(task)?;
    let data = Loader::new()?.load(&task, split)?;
    let project = Path::new(project);
    let docs = project.join("docs");
    fs::create_dir_all(&docs)?;
    let mut names = BTreeMap::new();
    for (number, document) in data.corpus.iter().enumerate() {
        let name = format!("{number:06}.txt");
        fs::write(docs.join(&name), data.document_text(document))?;
        names.insert(document.id.as_str(), name);
    }
    let relevance = data.relevance();
    let cases = project.join(format!("{}-{split}.jsonl", task.name));
    let mut file = fs::File::create(&cases)?;
    let mut written = 0;
    for query in data.judged_queries() {
        let evidence: Vec<_> = relevance[query.id.as_str()]
            .iter()
            .filter(|(_, score)| **score > 0)
            .map(|(document, _)| {
                names
                    .get(document)
                    .map(|name| json!({ "doc": format!("docs:{name}") }))
                    .ok_or_else(|| format!("{document} of query {} is not in the corpus", query.id))
            })
            .collect::<Result<_, _>>()?;
        if evidence.is_empty() {
            continue;
        }
        let case = json!({
            "question": query.text,
            "evidence": evidence,
            "split": split,
            "input_by": "jmteb",
        });
        writeln!(file, "{case}")?;
        written += 1;
    }
    println!(
        "{}: {} documents in {}, {written} cases in {} ({} {} at {})",
        task.name,
        data.corpus.len(),
        docs.display(),
        cases.display(),
        data.repository,
        data.split,
        data.revision,
    );
    Ok(())
}
