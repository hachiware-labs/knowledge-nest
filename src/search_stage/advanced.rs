use super::*;

pub(super) fn bm25f(
    db: &KnowledgeBase,
    q: &str,
    limit: usize,
    args: &ConfigValue,
    req: &SearchRequest,
    cancel: &Cancellation,
) -> Result<Found, StageError> {
    if q.trim().is_empty() || q.len() > 4096 || !(1..=100).contains(&limit) {
        return Err(argument(
            "Expected a query of 1–4096 bytes and limit of 1–100",
        ));
    }
    let scope = crate::engine::SearchScope {
        sources: req.settings.source_ids.as_deref().unwrap_or_default(),
        objects: req.settings.objects.as_deref().unwrap_or_default(),
    };
    if req
        .settings
        .source_ids
        .as_ref()
        .is_some_and(|ids| ids.is_empty() || ids.len() > 100)
    {
        return Err(argument("Expected 1–100 source IDs"));
    }
    crate::source::validate_scope(scope.sources).map_err(StageError::native)?;
    let settings = crate::engine::bm25f::Params {
        k1: number(field(args, "k1")),
        b: number(field(args, "b")),
        title_weight: number(field(args, "title_weight")),
    };
    let (hits, total) = db
        .index
        .snapshot()
        .bm25f(q, settings, scope, limit, cancel)
        .map_err(StageError::native)?;
    let hits = hits
        .into_iter()
        .map(|hit| {
            Ok(Hit {
                title: hit.title,
                score: hit.score.into(),
                evidence: evidence_value(&hit.evidence)?,
            })
        })
        .collect::<Result<_, StageError>>()?;
    Ok(Found { hits, total })
}

fn body(db: &KnowledgeBase, hit: &Hit, cancel: &Cancellation) -> Result<String, StageError> {
    Ok(db
        .read(&evidence_of(&hit.evidence)?, cancel)
        .map_err(StageError::native)?
        .content)
}

/// Retrieve the most selective terms of distinct leading documents. Favor
/// terms shared across documents, breaking ties by first appearance.
pub(super) fn feedback(
    db: &KnowledgeBase,
    q: &str,
    limit: f64,
    args: &ConfigValue,
    req: &SearchRequest,
    cancel: &Cancellation,
) -> Result<Found, StageError> {
    let docs = number(field(args, "documents")) as usize;
    let terms = number(field(args, "terms")) as usize;
    let mut base = keyword(db, q, limit.max(docs as f64), LongQuery::Trim, req, cancel)?;
    let mut seen = HashSet::new();
    let mut counts = HashMap::new();
    let original = q.to_lowercase();
    let index = db.index.snapshot();
    for hit in base
        .hits
        .iter()
        .filter(|h| seen.insert(document_id(&h.evidence)))
        .take(docs)
    {
        let excerpt = body(db, hit, cancel)?.chars().take(900).collect::<String>();
        if excerpt.trim().is_empty() {
            continue;
        }
        let selected = index
            .focused_query(&excerpt, terms * 2, cancel)
            .map_err(StageError::native)?;
        for term in selected.split_whitespace() {
            if term.chars().count() < 2 || original.contains(&term.to_lowercase()) {
                continue;
            }
            let pos = counts.len();
            counts.entry(term.to_owned()).or_insert((0usize, pos)).0 += 1;
        }
    }
    base.hits.truncate(limit as usize);
    let mut terms_by_frequency = counts.into_iter().collect::<Vec<_>>();
    terms_by_frequency.sort_by_key(|(_, (n, pos))| (std::cmp::Reverse(*n), *pos));
    let mut expanded = q.to_owned();
    for (word, _) in terms_by_frequency.into_iter().take(terms) {
        if expanded.len() + word.len() + 1 <= 4096 {
            expanded.push(' ');
            expanded.push_str(&word);
        }
    }
    if expanded == q {
        return Ok(base);
    }
    let extra = keyword(db, &expanded, limit, LongQuery::Trim, req, cancel)?;
    Ok(fuse_documents(
        &[base, extra],
        &[number(field(args, "original_weight")), 1.0],
        1.0,
        limit as usize,
    ))
}

fn identifiers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
}

pub(super) fn identifier_query(q: &str) -> bool {
    q.contains(['_', '/', '\\'])
        || q.contains("::")
        || q.contains("()")
        || identifiers(q).any(|s| {
            s.chars()
                .zip(s.chars().skip(1))
                .any(|(a, b)| a.is_lowercase() && b.is_uppercase())
        })
}

fn reference_line(line: &str, words: &HashSet<String>, kind: &str) -> bool {
    let line = line.trim_start();
    if ["//", "# ", "/*"].iter().any(|p| line.starts_with(p)) {
        return false;
    }
    let import = [
        "import ",
        "from ",
        "use ",
        "pub use ",
        "#include ",
        "require ",
        "using ",
    ]
    .iter()
    .any(|p| line.starts_with(p))
        || line.contains("require(");
    if kind == "import" && !import {
        return false;
    }
    let mut previous = "";
    static TOKEN: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}_]+").unwrap());
    for token in TOKEN.find_iter(line) {
        let word = token.as_str();
        if words.contains(&word.to_lowercase())
            && !matches!(
                previous,
                "fn" | "function" | "def" | "class" | "struct" | "interface" | "trait" | "enum"
            )
        {
            let after = &line[token.end()..];
            if kind != "call" || (!import && after.trim_start().starts_with('(')) {
                return true;
            }
        }
        previous = word;
    }
    false
}

pub(super) fn references(
    db: &KnowledgeBase,
    q: &str,
    limit: usize,
    args: &ConfigValue,
    req: &SearchRequest,
    cancel: &Cancellation,
) -> Result<Found, StageError> {
    if !(1..=100).contains(&limit) {
        return Err(argument("Expected limit 1–100"));
    }
    let kind = string_field(args, "kind").unwrap_or("any");
    let words = identifiers(q).map(str::to_lowercase).collect();
    let candidates = keyword(db, q, 100.0, LongQuery::Trim, req, cancel)?;
    let mut hits = Vec::new();
    for hit in candidates.hits {
        if body(db, &hit, cancel)?
            .lines()
            .any(|line| reference_line(line, &words, kind))
        {
            hits.push(hit);
        }
    }
    let total = hits.len();
    hits.truncate(limit);
    Ok(Found { hits, total })
}

// Retain one contribution per source revision per route. For a flat list
// all hits have equal support; the strongest weighted passage supplies evidence.
pub(super) fn weighted(results: &[Found], weights: &[f64], max: usize) -> Found {
    let mut ids = HashMap::new();
    let mut ranked: Vec<(Hit, f64)> = Vec::new();
    for (result, &weight) in results.iter().zip(weights) {
        if weight <= 0.0 {
            continue;
        }
        let (lo, hi) = result
            .hits
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| {
                (lo.min(h.score), hi.max(h.score))
            });
        let mut seen = HashSet::new();
        for hit in &result.hits {
            let source = field(&hit.evidence, "source").expect("retrieved source");
            let key = ["sourceId", "objectId", "version"].map(|k| string_field(source, k));
            if !seen.insert(key) {
                continue;
            }
            let score = weight
                * if hi > lo {
                    (hit.score - lo) / (hi - lo)
                } else {
                    1.0
                };
            let id = *ids.entry(key).or_insert_with(|| {
                ranked.push((
                    Hit {
                        score: 0.0,
                        ..hit.clone()
                    },
                    score,
                ));
                ranked.len() - 1
            });
            let (best, largest) = &mut ranked[id];
            if score > *largest {
                best.title.clone_from(&hit.title);
                best.evidence.clone_from(&hit.evidence);
                *largest = score;
            }
            best.score += score;
        }
    }
    ranked.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
    Found {
        total: ranked.len(),
        hits: ranked.into_iter().take(max).map(|p| p.0).collect(),
    }
}

pub(super) fn budget(found: &Found, args: &ConfigValue) -> f64 {
    let docs = found
        .hits
        .iter()
        .map(|h| document_id(&h.evidence))
        .collect::<HashSet<_>>()
        .len();
    let fraction = (docs as f64 / number(field(args, "full_at")))
        .clamp(number(field(args, "min_percent")) / 100.0, 1.0);
    (number(field(args, "budget_chars")) * fraction).ceil()
}

// Distinct full identifier matches in a sliding line window.
fn peak(text: &str, words: &HashSet<String>, width: usize) -> (usize, usize) {
    let mut last = HashMap::new();
    let mut best = (0, 0);
    for (i, line) in text.lines().enumerate() {
        for token in identifiers(line) {
            if let Some(word) = words.get(&token.to_lowercase()) {
                last.insert(word, i);
            }
        }
        last.retain(|_, n| i - *n < width);
        if last.len() > best.0 {
            best = (last.len(), i);
        }
    }
    best
}

#[cfg(test)]
#[test]
fn locality_counts_unique_tokens_and_expires_distant_lines() {
    let words = HashSet::from(["pump".to_owned(), "seal".to_owned()]);
    let code = "pump pump\npumper\nSeal();";
    assert_eq!(peak(code, &words, 2), (1, 0));
    assert_eq!(peak(code, &words, 3), (2, 2));
    assert!(!reference_line("// pump()", &words, "call"));
    assert!(!reference_line("def pump():", &words, "call"));
    assert!(reference_line("motor.pump ()", &words, "call"));
}

pub(super) fn locality(
    db: &KnowledgeBase,
    found: &mut Found,
    q: &str,
    args: &ConfigValue,
    cancel: &Cancellation,
) -> Result<(), StageError> {
    let words = identifiers(q).map(str::to_lowercase).collect();
    let count = (number(field(args, "candidates")) as usize).min(found.hits.len());
    let mut ranked = vec![];
    for (i, h) in found.hits[..count].iter().enumerate() {
        let matches = peak(
            &body(db, h, cancel)?,
            &words,
            number(field(args, "lines")) as usize,
        )
        .0;
        ranked.push((
            i as i64 - matches as i64 * number(field(args, "boost")) as i64,
            i,
            h.clone(),
        ));
    }
    ranked.sort_by_key(|x| (x.0, x.1));
    for (dest, (_, _, h)) in found.hits.iter_mut().zip(ranked) {
        *dest = h;
    }
    Ok(())
}

pub(super) fn focus(
    db: &KnowledgeBase,
    found: &Found,
    q: &str,
    radius: usize,
    cancel: &Cancellation,
) -> Result<Found, StageError> {
    let words = identifiers(q).map(str::to_lowercase).collect();
    let mut result = found.clone();
    for hit in &mut result.hits {
        let content = body(db, hit, cancel)?;
        let (score, anchor) = peak(&content, &words, 1);
        if score == 0 {
            continue;
        }
        let evidence = evidence_of(&hit.evidence)?;
        let start = anchor.saturating_sub(radius);
        let end = (anchor + radius + 1).min(content.lines().count());
        let first = evidence.range.start_line;
        set_number(
            &mut hit.evidence,
            &["range", "startLine"],
            (first + start) as f64,
        );
        set_number(
            &mut hit.evidence,
            &["range", "endLine"],
            (first + end - 1) as f64,
        );
        if let Some(bytes) = evidence.byte_range {
            let offset = |line| {
                content
                    .split_inclusive('\n')
                    .take(line)
                    .map(str::len)
                    .sum::<usize>()
                    + bytes.start
            };
            set_number(
                &mut hit.evidence,
                &["byteRange", "start"],
                offset(start) as f64,
            );
            set_number(&mut hit.evidence, &["byteRange", "end"], offset(end) as f64);
        }
    }
    Ok(result)
}
