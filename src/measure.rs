//! How a trial of an optimization is measured, and which of two trials is better
//! (docs/eval.md 7.1, 8 and 12.2).
//!
//! The optimization knows only `Measure`: it hands each one the trial, and gets values by name,
//! such as `ndcg@10`. A measure of the build that is there (`nest optimize` on a project made by
//! `nest init`) and a measure of the new store are both of this form. The values of all measures
//! are put together as `<measure>.<value>`, which the goal reads.
//!
//! Example: measures `own` and `mldr` give `own.evidence_recall@context` 0.42 and
//! `mldr.ndcg@10` 0.47. With `main: mldr.ndcg@10` and `keep: { own.evidence_recall@context:
//! { drop: 0.01 } }`, a trial is better when its `mldr.ndcg@10` is higher, and is left out when
//! its `own.evidence_recall@context` is below 0.41 while the base has 0.42.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde_json::Value;

use crate::settings::Step;

/// Complete module lists replacing the named sections of the base configuration.
pub type Sections = BTreeMap<String, Vec<Step>>;

/// One trial as a measure sees it.
pub struct Trial<'a> {
    /// Zero is the base.
    pub number: usize,
    /// Empty for the base.
    pub sections: &'a Sections,
}

/// What a measure gave for a trial.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measurement {
    /// The mean of each value over the cases, by name: `evidence_recall@context`, `ndcg@10`.
    pub values: BTreeMap<String, f64>,
    /// The report the measure wrote, to see the cases of the trial.
    pub report: Option<String>,
    /// The build evaluated by this measure, if any.
    pub build: Option<String>,
}

pub trait Measure {
    /// The name its values start with: `own` in `own.ndcg@10`.
    fn name(&self) -> &str;
    /// Measures a trial. An error leaves the trial out, with the reason.
    fn measure(&mut self, trial: &Trial<'_>) -> Result<Measurement, String>;
}

/// The values of a trial over every measure, by `<measure>.<value>`.
pub type Values = BTreeMap<String, f64>;

/// Adds the values of a measurement to `values`, each under the name of its measure.
pub fn join(values: &mut Values, measure: &str, measurement: &Measurement) {
    for (name, value) in &measurement.values {
        values.insert(format!("{measure}.{name}"), *value);
    }
}

/// A value that may not fall below the base's by more than `drop`.
#[derive(Clone, Debug, PartialEq)]
pub struct Keep {
    pub value: String,
    pub drop: f64,
}

/// What makes a trial better: the higher `main`, then the higher `tie`; and what leaves a trial
/// out: a value of `keep` that fell too far below the base's.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub main: String,
    pub tie: Option<String>,
    pub keep: Vec<Keep>,
}

impl Goal {
    /// The goal when an instruction gives none: the recall in context of `measure`, then its
    /// MRR at 10, as the optimization has always compared trials.
    pub fn of(measure: &str) -> Self {
        Self {
            main: format!("{measure}.evidence_recall@context"),
            tie: Some(format!("{measure}.mrr@10")),
            keep: Vec::new(),
        }
    }

    /// Reads `goal` of an instruction.
    pub fn parse(value: &Value) -> Result<Self, String> {
        let Value::Object(map) = value else {
            return Err("goal is a mapping with main, and tie and keep if needed.".into());
        };
        if let Some(key) = map
            .keys()
            .find(|key| !["main", "tie", "keep"].contains(&key.as_str()))
        {
            return Err(format!("goal has no entry {key}. Use main, tie and keep."));
        }
        let name = |key: &str| -> Result<Option<String>, String> {
            match map.get(key) {
                None => Ok(None),
                Some(Value::String(name)) if name.contains('.') => Ok(Some(name.clone())),
                Some(_) => Err(format!(
                    "goal.{key} names a value as <measure>.<value>, such as own.ndcg@10."
                )),
            }
        };
        let main = name("main")?.ok_or("goal has no main.")?;
        let tie = name("tie")?;
        let mut keep = Vec::new();
        match map.get("keep") {
            None => {}
            Some(Value::Object(kept)) => {
                for (value, rule) in kept {
                    let drop = rule
                        .get("drop")
                        .and_then(Value::as_f64)
                        .filter(|drop| drop.is_finite() && *drop >= 0.0)
                        .filter(|_| rule.as_object().is_some_and(|rule| rule.len() == 1))
                        .ok_or_else(|| {
                            format!("goal.keep.{value} is {{ drop: <a number, 0 or above> }}.")
                        })?;
                    if !value.contains('.') {
                        return Err(format!(
                            "goal.keep names a value as <measure>.<value>, not {value}."
                        ));
                    }
                    keep.push(Keep {
                        value: value.clone(),
                        drop,
                    });
                }
            }
            Some(_) => return Err("goal.keep is a mapping of values to { drop: … }.".into()),
        }
        Ok(Self { main, tie, keep })
    }

    /// The names of the values the goal reads, each once.
    pub fn names(&self) -> Vec<&str> {
        let mut names = vec![self.main.as_str()];
        for name in self
            .tie
            .as_deref()
            .into_iter()
            .chain(self.keep.iter().map(|keep| keep.value.as_str()))
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// An error when the values of a trial lack one the goal reads.
    pub fn check(&self, values: &Values) -> Result<(), String> {
        match self
            .names()
            .into_iter()
            .find(|name| !values.contains_key(*name))
        {
            None => Ok(()),
            Some(name) => Err(format!(
                "The goal reads {name}, which the measures do not give. They give {}.",
                values.keys().cloned().collect::<Vec<_>>().join(", ")
            )),
        }
    }

    /// Why a trial is left out: a value of `keep` fell below the base's by more than allowed.
    pub fn left_out(&self, base: &Values, trial: &Values) -> Option<String> {
        self.check_keep(base, trial, false)
    }

    /// While measuring, a missing value may still come from a later measure.
    pub(crate) fn early_rejection(&self, base: &Values, trial: &Values) -> Option<String> {
        self.check_keep(base, trial, true)
    }

    fn check_keep(&self, base: &Values, trial: &Values, partial: bool) -> Option<String> {
        self.keep.iter().find_map(|keep| {
            let (Some(base), Some(value)) = (base.get(&keep.value), trial.get(&keep.value)) else {
                return (!partial).then(|| format!("{} was not measured.", keep.value));
            };
            (*value < base - keep.drop - 1e-12).then(|| {
                format!(
                    "{} is {value:.4}, more than {} below the base's {base:.4}.",
                    keep.value, keep.drop
                )
            })
        })
    }

    /// The order of two trials, the better first.
    pub fn order(&self, a: &Values, b: &Values) -> Ordering {
        let get = |values: &Values, name: &str| values.get(name).copied().unwrap_or(f64::MIN);
        let by = |name: &str| get(b, name).total_cmp(&get(a, name));
        by(&self.main).then_with(|| self.tie.as_deref().map_or(Ordering::Equal, by))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(pairs: &[(&str, f64)]) -> Values {
        pairs
            .iter()
            .map(|(name, value)| ((*name).into(), *value))
            .collect()
    }

    #[test]
    fn orders_by_main_then_tie() {
        let goal = Goal::parse(&json!({ "main": "mldr.ndcg@10", "tie": "own.mrr@10" })).unwrap();
        let a = values(&[("mldr.ndcg@10", 0.5), ("own.mrr@10", 0.1)]);
        let b = values(&[("mldr.ndcg@10", 0.4), ("own.mrr@10", 0.9)]);
        let c = values(&[("mldr.ndcg@10", 0.5), ("own.mrr@10", 0.2)]);
        assert_eq!(goal.order(&a, &b), Ordering::Less);
        assert_eq!(goal.order(&a, &c), Ordering::Greater);
        assert_eq!(goal.order(&a, &a), Ordering::Equal);
    }

    #[test]
    fn leaves_out_a_trial_that_drops_a_kept_value_too_far() {
        let goal = Goal::parse(&json!({
            "main": "mldr.ndcg@10",
            "keep": { "own.evidence_recall@context": { "drop": 0.01 } },
        }))
        .unwrap();
        let base = values(&[("own.evidence_recall@context", 0.42)]);
        let near = values(&[("own.evidence_recall@context", 0.41)]);
        let far = values(&[("own.evidence_recall@context", 0.40)]);
        assert_eq!(goal.left_out(&base, &near), None);
        assert!(goal.left_out(&base, &far).unwrap().contains("0.4000"));
    }

    #[test]
    fn checks_that_the_measures_give_what_the_goal_reads() {
        let goal = Goal::of("eval");
        assert_eq!(goal.main, "eval.evidence_recall@context");
        let given = values(&[("eval.evidence_recall@context", 0.3)]);
        assert!(goal.check(&given).unwrap_err().contains("eval.mrr@10"));
        let mut measured = Values::new();
        join(
            &mut measured,
            "eval",
            &Measurement {
                values: [
                    ("evidence_recall@context".into(), 0.3),
                    ("mrr@10".into(), 0.2),
                ]
                .into_iter()
                .collect(),
                report: None,
                build: None,
            },
        );
        assert_eq!(goal.check(&measured), Ok(()));
    }

    #[test]
    fn refuses_a_goal_that_is_written_wrong() {
        assert!(Goal::parse(&json!({ "tie": "a.b" })).is_err());
        assert!(Goal::parse(&json!({ "main": "ndcg@10" })).is_err());
        assert!(Goal::parse(&json!({ "main": "a.b", "keep": { "a.c": { "drop": -1 } } })).is_err());
        assert!(Goal::parse(&json!({ "main": "a.b", "limits": {} })).is_err());
    }
}
