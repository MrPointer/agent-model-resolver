use std::collections::BTreeMap;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// The neutral effort levels, from lowest to highest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    #[value(name = "xhigh")]
    XHigh,
    Max,
}

impl Effort {
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// Levels that some models offer, but that are never selected, even if a policy's map names them.
const NEVER_USED: [&str; 2] = ["none", "minimal"];

#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    /// The level to use, or `None` if the model runs at its default.
    pub level: Option<String>,
    /// The level that the policy's map names, if the model cannot use it.
    pub unknown_level: Option<String>,
}

/// Chooses one of the model's `levels` for the requested effort.
pub fn choose(requested: Effort, map: &BTreeMap<Effort, String>, levels: &[String]) -> Choice {
    let mapped = map.get(&requested);
    if let Some(level) = mapped
        && !NEVER_USED.contains(&level.as_str())
        && levels.contains(level)
    {
        return Choice {
            level: Some(level.clone()),
            unknown_level: None,
        };
    }
    Choice {
        level: round(requested, levels).map(|effort| effort.name().to_owned()),
        unknown_level: mapped.cloned(),
    }
}

/// The next level at or above the requested one, or else the highest.
fn round(requested: Effort, levels: &[String]) -> Option<Effort> {
    let offered = || {
        let all = Effort::value_variants().iter().copied();
        all.filter(|effort| levels.iter().any(|level| level == effort.name()))
    };
    offered()
        .find(|effort| *effort >= requested)
        .or_else(|| offered().next_back())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    fn level(requested: Effort, names: &[&str]) -> Option<String> {
        choose(requested, &BTreeMap::new(), &levels(names)).level
    }

    #[test]
    fn uses_the_requested_level_if_the_model_has_it() {
        assert_eq!(
            level(Effort::High, &["low", "high", "max"]).as_deref(),
            Some("high")
        );
    }

    #[test]
    fn rounds_a_missing_level_up_to_the_next_one() {
        assert_eq!(
            level(Effort::Medium, &["max", "low", "xhigh"]).as_deref(),
            Some("xhigh")
        );
    }

    #[test]
    fn uses_the_highest_level_if_none_is_higher() {
        assert_eq!(
            level(Effort::Max, &["high", "low", "medium"]).as_deref(),
            Some("high")
        );
    }

    #[test]
    fn never_selects_none_or_minimal() {
        assert_eq!(
            level(Effort::Low, &["none", "minimal", "high"]).as_deref(),
            Some("high")
        );
        assert_eq!(level(Effort::Low, &["none", "minimal"]), None);

        let map = BTreeMap::from([(Effort::Low, "minimal".to_owned())]);
        let choice = choose(Effort::Low, &map, &levels(&["minimal", "low"]));
        assert_eq!(choice.level.as_deref(), Some("low"));
        assert_eq!(choice.unknown_level.as_deref(), Some("minimal"));
    }

    #[test]
    fn the_map_wins_for_the_levels_it_covers() {
        let map = BTreeMap::from([(Effort::High, "persistent".to_owned())]);
        let names = levels(&["low", "high", "persistent"]);
        assert_eq!(
            choose(Effort::High, &map, &names).level.as_deref(),
            Some("persistent")
        );
        assert_eq!(
            choose(Effort::Low, &map, &names).level.as_deref(),
            Some("low")
        );
    }

    #[test]
    fn rounds_the_requested_effort_if_the_map_names_a_missing_level() {
        let map = BTreeMap::from([(Effort::Medium, "max".to_owned())]);
        let choice = choose(Effort::Medium, &map, &levels(&["low", "high"]));
        assert_eq!(choice.level.as_deref(), Some("high"));
        assert_eq!(choice.unknown_level.as_deref(), Some("max"));
    }
}
