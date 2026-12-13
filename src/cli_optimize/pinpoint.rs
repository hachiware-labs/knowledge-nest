//! Offline dev results only. Never run an agent during a search trial.
use super::*;
use std::collections::{BTreeMap, HashSet};

pub(super) const NAMES: [&str; 4] = [
    "hunk_recall",
    "hunk_hit_recall",
    "shown_hit_rate",
    "grounded_recall",
];

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    config: String,
    folders: Vec<String>,
}

pub(super) struct Scores(Vec<(Value, crate::measure::Values)>);

fn key(config: &ConfigValue) -> Value {
    let mut result = json!({});
    for section in ["transform", "index", "search"] {
        result[section] = json!(config.get(section));
    }
    result
}

fn lines(path: &Path) -> Result<Vec<Value>, String> {
    std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .lines()
        .map(|s| serde_json::from_str(s).map_err(|e| format!("{}: {e}", path.display())))
        .collect()
}

fn count(v: &Value, k: &str) -> Result<u64, String> {
    v[k].as_u64()
        .ok_or_else(|| format!("Missing or invalid {k} in pinpoint results"))
}

impl Scores {
    pub(super) fn load(path: &Path) -> Result<Self, String> {
        let entries: Vec<Entry> = serde_json::from_str(
            &std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )
        .map_err(|e| e.to_string())?;
        let root = path.parent().unwrap_or(Path::new("."));
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut reference = None;
        let mut conditions = None;
        if entries.is_empty() {
            return Err("Missing pinpoint configurations".into());
        }
        for entry in entries {
            let text =
                std::fs::read_to_string(root.join(entry.config)).map_err(|e| e.to_string())?;
            let config = key(&crate::yaml_config::parse_config(&text)
                .map_err(|e| e.message)?
                .value);
            if all.iter().any(|(k, _)| k == &config) {
                return Err("Duplicate pinpoint configuration".into());
            }
            let mut tool = None;
            let mut tasks = BTreeMap::new();
            let mut sums = BTreeMap::new();
            for folder in entry.folders {
                let p = root
                    .join(folder)
                    .canonicalize()
                    .map_err(|e| e.to_string())?;
                if !seen.insert(p.clone()) {
                    return Err("Duplicate pinpoint folder".into());
                }
                let meta: Value = serde_json::from_str(
                    &std::fs::read_to_string(p.join("run.json")).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                let mut cond = meta["conditions"].clone();
                // A single-tool run names itself as baseline.
                cond.as_object_mut()
                    .ok_or("Missing pinpoint conditions")?
                    .remove("baseline");
                let signature = json!([
                    cond,
                    meta["time_limit_s"],
                    meta["pinpoint_bench"],
                    meta["prompts"]
                ]);
                if meta["tool"]["name"] != "knowledge-nest"
                    || tool.get_or_insert(meta["tool"].clone()) != &meta["tool"]
                    || conditions.get_or_insert(signature.clone()) != &signature
                {
                    return Err("Different pinpoint tool or conditions".into());
                }
                let mut stages = BTreeMap::new();
                let mut hunks = HashSet::new();
                for d in lines(&p.join("diagnostics.jsonl"))? {
                    if d["split"] != "dev" {
                        return Err("pinpoint needs dev-only diagnostics".into());
                    }
                    let id = (
                        d["task"].as_str().ok_or("Missing task")?.to_owned(),
                        count(&d, "run")?,
                    );
                    if !hunks.insert((
                        id.clone(),
                        d["file"].as_str().ok_or("Missing file")?.to_owned(),
                        count(&d, "hunk")?,
                    )) {
                        return Err("Duplicate diagnostic hunk".into());
                    }
                    let c = stages.entry(id).or_insert([0u64; 4]);
                    c[0] += 1;
                    match d["stage"].as_str() {
                        Some("shown_hit") => {
                            c[1] += 1;
                            c[2] += 1;
                            c[3] += 1
                        }
                        Some("answer_miss") => c[1] += 1,
                        Some("unseen_hit") => c[2] += 1,
                        Some("file_miss" | "range_miss") => {}
                        _ => return Err("Unknown pinpoint stage".into()),
                    }
                }
                let mut ids = BTreeMap::new();
                let runs = count(&meta, "runs")?;
                for row in lines(&p.join("tasks.jsonl"))? {
                    if row["split"] != "dev" || !row["excluded"].is_null() {
                        return Err("pinpoint needs scored dev runs only".into());
                    }
                    let name = row["task"].as_str().ok_or("Missing task")?.to_owned();
                    let run = count(&row, "run")?;
                    let [n, r, h, s] = stages
                        .remove(&(name.clone(), run))
                        .ok_or("Missing pinpoint diagnostics")?;
                    if n != count(&row, "gold_hunks")?
                        || r != count(&row, "hunks_reached")?
                        || h != count(&row, "hunks_hit")?
                    {
                        return Err("Pinpoint diagnostics disagree with official scores".into());
                    }
                    *ids.entry(name.clone()).or_insert(0u64) += 1;
                    let repo = &meta["repositories"][&name];
                    if repo["hash"].is_null() {
                        return Err("Missing repository hash".into());
                    }
                    let record = tasks
                        .entry(name.clone())
                        .or_insert((repo.clone(), n, 0usize));
                    if record.0 != *repo || record.1 != n || run == 0 || run > runs {
                        return Err("Changed task or invalid run".into());
                    }
                    record.2 += 1;
                    let sum = sums.entry(name).or_insert([0u64; 4]);
                    for (a, b) in sum.iter_mut().zip([n, r, h, s]) {
                        *a += b
                    }
                }
                if ids.is_empty() || !stages.is_empty() || ids.values().any(|n| *n != runs) {
                    return Err("Incomplete pinpoint runs".into());
                }
            }
            if tasks.is_empty() || reference.get_or_insert(tasks.clone()) != &tasks {
                return Err("Different dev tasks or run counts".into());
            }
            let mut values = crate::measure::Values::new();
            for [n, r, h, s] in sums.values().copied() {
                for (name, v) in NAMES.into_iter().zip([
                    r as f64 / n as f64,
                    h as f64 / n as f64,
                    s as f64 / r.max(1) as f64,
                    s as f64 / n as f64,
                ]) {
                    *values.entry(name.to_owned()).or_default() += v / sums.len() as f64;
                }
            }
            all.push((config, values));
        }
        Ok(Self(all))
    }
    pub(super) fn for_config(
        &self,
        config: &ConfigValue,
    ) -> Result<crate::measure::Values, String> {
        let k = key(config);
        self.0
            .iter()
            .find(|(c, _)| *c == k)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| "No matching pinpoint dev results for transform/index/search".into())
    }
}
