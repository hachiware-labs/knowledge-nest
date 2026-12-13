//! Literal, case-sensitive spelling rules for keyword terms. Never rewrite stored evidence.
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// External files use the same multiline syntax as the corresponding module arguments.
pub(crate) fn read_rules(path: &str, field: &str) -> Result<String, String> {
    read_dictionary(path)?
        .get(field)
        .and_then(crate::config_value::ConfigValue::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("Dictionary {path} needs a {field} section."))
}

pub(crate) fn read_dictionary(path: &str) -> Result<crate::config_value::ConfigValue, String> {
    use crate::config_value::ConfigValue;
    let source =
        std::fs::read_to_string(path).map_err(|e| format!("Cannot read dictionary {path}: {e}"))?;
    let parsed = crate::yaml_config::parse_config(&source)
        .map_err(|e| format!("Invalid dictionary {path}: {}", e.message))?;
    let ConfigValue::Object(entries) = &parsed.value else {
        return Err("Expected a dictionary mapping.".into());
    };
    for (name, value) in entries {
        let Some(rules) = value.as_str().filter(|s| !s.trim().is_empty()) else {
            return Err(format!("Expected nonempty {name} rules in {path}."));
        };
        match name.as_str() {
            "canonicalize" => {
                Canonicalizer::parse(rules).map_err(|e| format!("{path}: {e}"))?;
            }
            "synonyms" => {
                if !valid_synonyms(rules) {
                    return Err(format!(
                        "Invalid synonyms in {path}. Use source => alternative."
                    ));
                }
            }
            _ => return Err(format!("Unexpected dictionary key {name} in {path}.")),
        }
    }
    Ok(parsed.value)
}

pub(crate) fn valid_synonyms(rules: &str) -> bool {
    rules.lines().filter(|l| !l.trim().is_empty()).all(|line| {
        line.split_once("=>").is_some_and(|(from, to)| {
            !from.trim().is_empty() && to.chars().any(char::is_alphanumeric) && !to.contains("=>")
        })
    })
}

pub(crate) struct Canonicalizer {
    pattern: regex::Regex,
    replacements: HashMap<String, String>,
}

impl Canonicalizer {
    pub(crate) fn parse(rules: &str) -> Result<Self, &'static str> {
        let mut replacements = HashMap::new();
        for line in rules.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (from, to) = line
                .split_once("=>")
                .ok_or("Write one variant => canonical form per line.")?;
            let (from, to) = (from.trim(), to.trim());
            if !from.chars().any(char::is_alphanumeric)
                || !to.chars().any(char::is_alphanumeric)
                || to.contains("=>")
                || to.len() > 240
                || from == to
            {
                return Err(
                    "Use distinct, nonempty spellings and a canonical form of at most 240 UTF-8 bytes.",
                );
            }
            if replacements
                .insert(from.to_owned(), to.to_owned())
                .is_some()
            {
                return Err("Each spelling can appear on the left only once.");
            }
        }
        if replacements.is_empty() {
            return Err("Provide at least one spelling rule.");
        }
        if replacements.values().any(|v| replacements.contains_key(v)) {
            return Err(
                "Map variants directly to a final spelling. Chains and cycles are not supported.",
            );
        }
        // Include destinations so サーバ => サーバー does not extend サーバー again.
        let forms: HashSet<_> = replacements.keys().chain(replacements.values()).collect();
        let mut forms: Vec<_> = forms.into_iter().collect();
        forms.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        let pattern = forms
            .iter()
            .map(|s| regex::escape(s))
            .collect::<Vec<_>>()
            .join("|");
        let pattern =
            regex::Regex::new(&pattern).map_err(|_| "The spelling dictionary is too large.")?;
        Ok(Self {
            pattern,
            replacements,
        })
    }

    pub(crate) fn apply<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let mut result = String::new();
        let mut end = 0;
        for m in self.pattern.find_iter(text) {
            if let Some(value) = self.replacements.get(m.as_str()) {
                result.push_str(&text[end..m.start()]);
                result.push_str(value);
                end = m.end();
            }
        }
        if end == 0 {
            return Cow::Borrowed(text);
        }
        result.push_str(&text[end..]);
        Cow::Owned(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_canonical_forms_and_prefers_longest_literal() {
        let rules =
            Canonicalizer::parse("サーバ => サーバー\nDB => database\nDBMS => engine\na.b => $1")
                .unwrap();
        assert_eq!(
            rules.apply("サーバとサーバー DBMS DB a.b axb"),
            "サーバーとサーバー engine database $1 axb"
        );
        assert!(matches!(rules.apply("サーバー"), Cow::Borrowed(_)));
    }

    #[test]
    fn rejects_ambiguous_or_broken_rules() {
        for s in [
            " ",
            "a",
            "a => ",
            "a => a",
            "a => b => c",
            "a => b\na => c",
            "a => b\nb => a",
            "a => b\nb => c",
        ] {
            assert!(Canonicalizer::parse(s).is_err(), "{s}");
        }
    }
}
