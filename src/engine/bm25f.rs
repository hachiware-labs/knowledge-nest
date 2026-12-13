//! Fielded BM25 over existing chunk postings. Scope limits returned chunks;
//! document frequency and average field lengths belong to the whole index.
use super::*;
use std::collections::HashMap;
use tantivy::{DocSet, postings::Postings};

pub(crate) struct Params {
    pub k1: f64,
    pub b: f64,
    pub title_weight: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct Stats {
    lengths: [u64; 2],
    n: f64,
}

impl KeywordSnapshot<'_> {
    fn stats(&self, cancel: &Cancellation) -> Result<Stats> {
        let revision = self.revision();
        if let Some((id, stats)) = self.index.stats.lock().map_err(|_| Error::Index)?.as_ref()
            && *id == revision
        {
            return Ok(*stats);
        }
        let index = self.index;
        // The same membership marker occurs on whole-document metadata.
        // Only units with indexed fields contribute to field statistics.
        let segments = self.searcher.segment_readers();
        let mut lengths = [0u64; 2];
        let mut n = 0.0;
        for segment in segments {
            let title = segment.get_fieldnorms_reader(index.title_terms)?;
            let body = segment.get_fieldnorms_reader(index.body_terms)?;
            for id in 0..segment.max_doc() {
                if id % 4096 == 0 {
                    cancel.check()?;
                }
                if segment.is_deleted(id) {
                    continue;
                }
                let (t, b) = (title.fieldnorm(id), body.fieldnorm(id));
                if t > 0 || b > 0 {
                    n += 1.0;
                    lengths[0] += u64::from(b);
                    lengths[1] += u64::from(t);
                }
            }
        }
        let stats = Stats { lengths, n };
        *index.stats.lock().map_err(|_| Error::Index)? = Some((revision, stats));
        Ok(stats)
    }

    pub(crate) fn bm25f(
        &self,
        input: &str,
        params: Params,
        scope: SearchScope<'_>,
        limit: usize,
        cancel: &Cancellation,
    ) -> Result<(Vec<SearchHit>, usize)> {
        cancel.check()?;
        validate_query_input(input)?;
        let index = self.index;
        let canonical = index.canonicalize(input);
        let words = match &index.tokenizer {
            KeywordTokenizer::Japanese(tok) => {
                let (words, light) = tok.query_terms(&canonical)?;
                let filtered = words
                    .iter()
                    .filter(|w| !light.contains(*w))
                    .cloned()
                    .collect::<Vec<_>>();
                if filtered.iter().any(|s| s != GAP) {
                    filtered
                } else {
                    words
                }
                .join(" ")
            }
            tok => tok.indexed_terms(&canonical)?,
        };
        let mut tokenizer = index
            .index
            .tokenizers()
            .get(index.tokenizer.words())
            .ok_or(Error::Index)?;
        let mut stream = tokenizer.token_stream(&words);
        let mut terms = Vec::new();
        while stream.advance() {
            let word = &stream.token().text;
            if word != GAP && word != "!" && word.len() <= MAX_TERM_BYTES && !terms.contains(word) {
                terms.push(word.clone());
                if terms.len() == MAX_QUERY_TERMS {
                    break;
                }
            }
        }
        if terms.is_empty() {
            return Ok((vec![], 0));
        }
        let segments = self.searcher.segment_readers();
        let Stats { lengths, n } = self.stats(cancel)?;
        if n == 0.0 {
            return Ok((vec![], 0));
        }
        let mut fields = Vec::new();
        for (field, weight) in [
            (index.body_terms, 1.0),
            (index.title_terms, params.title_weight),
        ] {
            if weight == 0.0 {
                continue;
            }
            let mut readers = Vec::new();
            let length = lengths[usize::from(field == index.title_terms)];
            for segment in segments {
                let inverted = segment.inverted_index(field)?;
                readers.push((inverted, segment.get_fieldnorms_reader(field)?));
            }
            fields.push((
                field,
                weight,
                (length as f64 / n).max(f64::EPSILON),
                readers,
            ));
        }
        let mut scores = HashMap::<DocAddress, f64>::new();
        for word in terms {
            cancel.check()?;
            let mut tf = HashMap::<DocAddress, f64>::new();
            for (field, weight, avg, readers) in &fields {
                let term = Term::from_field_text(*field, &word);
                for (ord, (inv, norm)) in readers.iter().enumerate() {
                    let Some(mut docs) = inv
                        .read_postings(&term, IndexRecordOption::WithFreqs)
                        .map_err(|_| Error::Index)?
                    else {
                        continue;
                    };
                    while docs.doc() != TERMINATED {
                        let doc = docs.doc();
                        if !segments[ord].is_deleted(doc) {
                            let denom = 1.0 - params.b
                                + params.b * f64::from(norm.fieldnorm(doc).max(1)) / avg;
                            *tf.entry(DocAddress::new(ord as u32, doc)).or_default() +=
                                weight * f64::from(docs.term_freq()) / denom;
                        }
                        docs.advance();
                        if tf.len() % 4096 == 0 {
                            cancel.check()?;
                        }
                    }
                }
            }
            let idf = ((n + 1.0) / (tf.len() as f64 + 0.5)).ln();
            for (addr, freq) in tf {
                *scores.entry(addr).or_default() +=
                    idf * (params.k1 + 1.0) * freq / (params.k1 + freq);
            }
        }
        if !scope.objects.is_empty() || !scope.sources.is_empty() {
            let query = self.scoped(tantivy::query::AllQuery, scope);
            let weight = query.weight(EnableScoring::disabled_from_searcher(&self.searcher))?;
            let mut allowed = HashMap::new();
            for (ord, segment) in segments.iter().enumerate() {
                let mut scorer = weight.scorer(segment, 1.0)?;
                while scorer.doc() != TERMINATED {
                    cancel.check()?;
                    let address = DocAddress::new(ord as u32, scorer.doc());
                    if let Some(score) = scores.remove(&address) {
                        allowed.insert(address, score);
                    }
                    scorer.advance();
                }
            }
            scores = allowed;
        }
        let mut ranked: Vec<_> = scores.into_iter().collect();
        let count = ranked.len();
        let by_score =
            |(a, x): &(DocAddress, f64), (b, y): &(DocAddress, f64)| y.total_cmp(x).then(a.cmp(b));
        if count > limit {
            ranked.select_nth_unstable_by(limit, by_score);
            ranked.truncate(limit);
        }
        ranked.sort_by(by_score);
        let mut hits = Vec::new();
        for (address, score) in ranked {
            cancel.check()?;
            let doc: TantivyDocument = self.searcher.doc(address)?;
            hits.push(SearchHit {
                title: stored(&doc, index.title)?.to_owned(),
                score: score as f32,
                evidence: index.evidence(&doc)?,
            });
        }
        Ok((hits, count))
    }
}
