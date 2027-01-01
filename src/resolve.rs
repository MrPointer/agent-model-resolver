use std::collections::BTreeMap;

use clap::ValueEnum;

use crate::catalog::{Catalog, Model, Name};
use crate::effort::{self, Effort};
use crate::output::{Choice, Exclusions, Sizes, UnassignedFamily, Warning};
use crate::policy::{Entry, Section, Size, Target};

pub struct Resolver<'a> {
    pub section: &'a Section,
    pub catalog: &'a Catalog,
    pub exclusions: &'a Exclusions,
}

/// A usable policy entry, before its effort is chosen.
struct Candidate<'a> {
    /// Where the entry is in the policy, for warnings.
    place: String,
    entry: &'a Entry,
    model: &'a Model,
}

impl<'a> Resolver<'a> {
    /// The ranked options for one size and effort.
    pub fn resolve(&self, size: Size, effort: Effort) -> (Vec<Choice>, Vec<Warning>) {
        let mut warnings = self.unmatched_exclusions();
        let candidates = self.candidates(size, &mut warnings);
        let options = self.choices(&candidates, effort, &mut warnings);
        (options, warnings)
    }

    /// The ranked options for every size and effort.
    pub fn list(&self) -> (Sizes, Vec<Warning>) {
        let mut warnings = self.unmatched_exclusions();
        let mut sizes = BTreeMap::new();
        for size in Size::value_variants() {
            let candidates = self.candidates(*size, &mut warnings);
            let efforts = Effort::value_variants()
                .iter()
                .map(|effort| (*effort, self.choices(&candidates, *effort, &mut warnings)))
                .collect();
            sizes.insert(*size, efforts);
        }
        (sizes, warnings)
    }

    /// Whether every entry of these sizes matches a model, apart from those of excluded providers.
    pub fn matches_every_entry(&self, sizes: &[Size]) -> bool {
        let mut entries = sizes
            .iter()
            .filter_map(|size| self.section.sizes.get(size))
            .flatten()
            .filter(|entry| !self.is_provider_excluded(entry));
        entries.all(|entry| self.find(&entry.target).is_some())
    }

    /// The families that the harness offers, but the policy neither uses nor ignores.
    pub fn unassigned_families(&self) -> Vec<UnassignedFamily> {
        let ignore = &self.section.ignore;
        let used: Vec<&Name> = self
            .entries()
            .filter_map(|entry| match &entry.target {
                Target::Family(family) => Some(family),
                Target::Model(id) => self.pinned(id).map(family_or_id),
            })
            .collect();

        let mut unassigned: Vec<&Name> = Vec::new();
        for model in &self.catalog.models {
            let family = family_or_id(model);
            let ignored = ignore.providers.contains(&model.id.provider)
                || ignore.models.contains(&model.id)
                || ignore.families.contains(family);
            if !ignored && !used.contains(&family) && !unassigned.contains(&family) {
                unassigned.push(family);
            }
        }
        unassigned
            .into_iter()
            .map(|family| {
                let name = family.value(self.catalog.harness);
                let message = format!(
                    "`{name}` is not in your policy. Add it to a size or to the ignore list."
                );
                UnassignedFamily { name, message }
            })
            .collect()
    }

    /// The usable entries of a size, in policy order.
    fn candidates(&self, size: Size, warnings: &mut Vec<Warning>) -> Vec<Candidate<'a>> {
        let harness = self.catalog.harness;
        let entries = self.section.sizes.get(&size).map_or(&[][..], Vec::as_slice);
        let mut candidates: Vec<Candidate> = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let name = entry.target.name();
            if self.is_provider_excluded(entry) {
                continue;
            }
            let place = format!(
                "Size `{}`, entry {} (`{}`)",
                size.name(),
                index + 1,
                name.value(harness)
            );
            let Some(model) = self.find(&entry.target) else {
                warnings.push(Warning {
                    code: "unusable_entry",
                    message: format!("{place} is skipped. {}", self.unusable_reason(entry)),
                });
                continue;
            };
            if self.excluded_models().any(|excluded| excluded == model.id) {
                continue;
            }
            if candidates.iter().any(|other| other.model.id == model.id) {
                warnings.push(Warning {
                    code: "repeated_model",
                    message: format!("{place} is skipped. An earlier entry gives the same model."),
                });
                continue;
            }
            warnings.extend(self.ambiguous_family(entry, &place));
            candidates.push(Candidate {
                place,
                entry,
                model,
            });
        }
        candidates
    }

    fn choices(
        &self,
        candidates: &[Candidate],
        requested: Effort,
        warnings: &mut Vec<Warning>,
    ) -> Vec<Choice> {
        let choice = |candidate: &Candidate| {
            let Candidate {
                place,
                entry,
                model,
            } = candidate;
            let effort::Choice {
                level,
                unknown_level,
            } = effort::choose(requested, &entry.effort, &model.levels);
            if let Some(unknown) = unknown_level {
                let requested = requested.name();
                let used = level.as_deref().map_or_else(
                    || "the model's default effort".to_owned(),
                    |level| format!("`{level}`"),
                );
                warnings.push(Warning {
                    code: "unknown_effort_level",
                    message: format!(
                        "{place} maps effort `{requested}` to `{unknown}`, which cannot be used. \
                         It uses {used} instead."
                    ),
                });
            }
            Choice {
                dispatch: self.catalog.dispatch(model, level.as_deref()),
                provider: model.id.provider.clone(),
                requested_effort: requested,
                effort: level,
                status: model.status.clone(),
            }
        };
        candidates.iter().map(choice).collect()
    }

    /// Exclusions that match no entry of any size, which are probably typos.
    fn unmatched_exclusions(&self) -> Vec<Warning> {
        let harness = self.catalog.harness;
        let has_provider = |provider: &String| {
            self.entries()
                .any(|entry| entry.target.name().provider == *provider)
        };
        let has_model = |value: &String| {
            Name::parse(harness, without_level(value)).is_some_and(|name| {
                self.entries()
                    .filter_map(|entry| self.find(&entry.target))
                    .any(|model| model.id == name)
            })
        };
        let warning = |flag: &str, value: &String| Warning {
            code: "unmatched_exclusion",
            message: format!("`{flag} {value}` matches nothing in the policy."),
        };

        let Exclusions { providers, models } = self.exclusions;
        let providers = providers.iter().filter(|provider| !has_provider(provider));
        let models = models.iter().filter(|model| !has_model(model));
        providers
            .map(|provider| warning("--exclude-provider", provider))
            .chain(models.map(|model| warning("--exclude", model)))
            .collect()
    }

    fn entries(&self) -> impl Iterator<Item = &'a Entry> {
        self.section.sizes.values().flatten()
    }

    fn is_provider_excluded(&self, entry: &Entry) -> bool {
        let provider = &entry.target.name().provider;
        self.exclusions.providers.contains(provider)
    }

    fn excluded_models(&self) -> impl Iterator<Item = Name> {
        let values = self.exclusions.models.iter();
        values.filter_map(|value| Name::parse(self.catalog.harness, without_level(value)))
    }

    fn find(&self, target: &Target) -> Option<&'a Model> {
        match target {
            Target::Family(family) => self.newest_members(family).first().copied(),
            Target::Model(id) => self.pinned(id).filter(|model| !is_deprecated(model)),
        }
    }

    /// The usable members of a family that share the newest release date, sorted by name.
    fn newest_members(&self, family: &Name) -> Vec<&'a Model> {
        let mut members: Vec<&Model> = self
            .members(family)
            .filter(|model| is_family_candidate(model))
            .collect();
        members.sort_by(|left, right| {
            let newest_first = right.released.total_cmp(&left.released);
            newest_first.then_with(|| left.id.name.cmp(&right.id.name))
        });
        if let Some(newest) = members.first().map(|model| model.released) {
            members.retain(|model| model.released.total_cmp(&newest).is_eq());
        }
        members
    }

    fn members(&self, family: &Name) -> impl Iterator<Item = &'a Model> {
        let models = self.catalog.models.iter();
        models.filter(move |model| model.family.as_ref() == Some(family))
    }

    /// The exact model, whatever its status.
    fn pinned(&self, id: &Name) -> Option<&'a Model> {
        if !self.catalog.harness.accepts_pinned_models() {
            return None;
        }
        self.catalog.models.iter().find(|model| model.id == *id)
    }

    /// A warning if a family has several newest members, so that the choice between them is by name.
    fn ambiguous_family(&self, entry: &Entry, place: &str) -> Option<Warning> {
        let Target::Family(family) = &entry.target else {
            return None;
        };
        let members = self.newest_members(family);
        if members.len() < 2 {
            return None;
        }
        let names: Vec<_> = members
            .iter()
            .map(|model| format!("`{}`", model.id.value(self.catalog.harness)))
            .collect();
        Some(Warning {
            code: "ambiguous_family",
            message: format!(
                "{place} has several newest models with the same release date: {}. The first one \
                 is used.",
                names.join(", ")
            ),
        })
    }

    fn unusable_reason(&self, entry: &Entry) -> String {
        let harness = self.catalog.harness;
        match &entry.target {
            Target::Model(_) if !harness.accepts_pinned_models() => format!(
                "`{}` accepts only families, not exact models.",
                harness.name()
            ),
            Target::Model(id) if self.pinned(id).is_some() => "The model is deprecated.".to_owned(),
            Target::Model(_) => format!("`{}` offers no such model.", harness.name()),
            Target::Family(family) if self.members(family).next().is_some() => {
                "The family has no active member, apart from `-fast` and `-latest` names."
                    .to_owned()
            }
            Target::Family(_) => format!("`{}` offers no such family.", harness.name()),
        }
    }
}

/// A model without a family stands for itself.
fn family_or_id(model: &Model) -> &Name {
    model.family.as_ref().unwrap_or(&model.id)
}

/// Whether a family entry can use the model. A harness that reports no status offers only usable
/// models. A `-fast` name is a variant of another model, and a `-latest` name hides the version.
fn is_family_candidate(model: &Model) -> bool {
    let is_active = model
        .status
        .as_ref()
        .is_none_or(|status| status == "active");
    let name = &model.id.name;
    is_active && !name.ends_with("-fast") && !name.ends_with("-latest")
}

fn is_deprecated(model: &Model) -> bool {
    model.status.as_deref() == Some("deprecated")
}

/// Removes the effort level from a value such as `openai/gpt-6.2-sol#high`.
fn without_level(value: &str) -> &str {
    value.split_once('#').map_or(value, |(model, _)| model)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::harness::Harness;
    use crate::policy::Ignore;

    const HARNESS: Harness = Harness::OpenCode;

    fn name(value: &str) -> Name {
        Name::parse(HARNESS, value).expect("a valid name")
    }

    fn model(id: &str, family: Option<&str>, levels: &[&str]) -> Model {
        Model {
            id: name(id),
            family: family.map(name),
            levels: levels.iter().map(ToString::to_string).collect(),
            status: Some("active".to_owned()),
            released: 0.0,
        }
    }

    /// A member of the family `openai/sol`.
    fn sol(id: &str, released: f64, status: &str) -> Model {
        Model {
            status: Some(status.to_owned()),
            released,
            ..model(id, Some("openai/sol"), &["high"])
        }
    }

    /// Resolves one entry with these models, and returns the dispatch values and the warnings.
    fn resolve_one(entry: Entry, models: Vec<Model>) -> (Vec<String>, Vec<Warning>) {
        let catalog = Catalog {
            harness: HARNESS,
            models,
        };
        let resolver = Resolver {
            section: &section(vec![entry]),
            catalog: &catalog,
            exclusions: &Exclusions::default(),
        };
        let (options, warnings) = resolver.resolve(Size::L, Effort::High);
        let options = options.into_iter().map(|option| option.dispatch);
        (options.collect(), warnings)
    }

    /// Two members of one family, a family that two providers offer, and a model without a family
    /// or effort levels.
    fn catalog() -> Catalog {
        Catalog {
            harness: HARNESS,
            models: vec![
                model("openai/sol-2", Some("openai/sol"), &["low", "high"]),
                model("openai/sol-1", Some("openai/sol"), &["low", "high"]),
                model("openai/nova-1", Some("openai/nova"), &["high"]),
                model("other/nova-1", Some("other/nova"), &["high"]),
                model("other/free", None, &[]),
            ],
        }
    }

    fn pinned(value: &str) -> Entry {
        Entry {
            target: Target::Model(name(value)),
            effort: BTreeMap::new(),
        }
    }

    fn family(value: &str) -> Entry {
        Entry {
            target: Target::Family(name(value)),
            effort: BTreeMap::new(),
        }
    }

    fn section(entries: Vec<Entry>) -> Section {
        Section {
            sizes: BTreeMap::from([(Size::L, entries)]),
            ignore: Ignore::default(),
        }
    }

    /// Resolves size `l` at effort `high`, without these providers and models.
    fn resolve(
        section: &Section,
        providers: &[&str],
        models: &[&str],
    ) -> (Vec<Choice>, Vec<Warning>) {
        let exclusions = Exclusions {
            providers: providers.iter().map(ToString::to_string).collect(),
            models: models.iter().map(ToString::to_string).collect(),
        };
        let catalog = catalog();
        let resolver = Resolver {
            section,
            catalog: &catalog,
            exclusions: &exclusions,
        };
        resolver.resolve(Size::L, Effort::High)
    }

    fn dispatches(section: &Section, providers: &[&str], models: &[&str]) -> Vec<String> {
        let (options, _) = resolve(section, providers, models);
        options.into_iter().map(|option| option.dispatch).collect()
    }

    fn codes(warnings: &[Warning]) -> Vec<&str> {
        warnings.iter().map(|warning| warning.code).collect()
    }

    fn unassigned(section: &Section) -> Vec<String> {
        let catalog = catalog();
        let resolver = Resolver {
            section,
            catalog: &catalog,
            exclusions: &Exclusions::default(),
        };
        let families = resolver.unassigned_families();
        families.into_iter().map(|family| family.name).collect()
    }

    #[test]
    fn a_dispatch_names_the_provider_the_model_and_the_level() {
        let section = section(vec![pinned("other/nova-1"), pinned("openai/sol-1")]);
        assert_eq!(
            dispatches(&section, &[], &[]),
            ["other/nova-1#high", "openai/sol-1#high"]
        );
    }

    #[test]
    fn a_family_uses_its_newest_active_member() {
        let models = vec![
            sol("openai/sol-1", 1.0, "active"),
            sol("openai/sol-3", 3.0, "active"),
            sol("openai/sol-2", 2.0, "active"),
            sol("openai/sol-4", 4.0, "beta"),
            sol("openai/sol-5", 5.0, "deprecated"),
        ];
        let (options, warnings) = resolve_one(family("openai/sol"), models);
        assert_eq!(options, ["openai/sol-3#high"]);
        assert_eq!(warnings, []);
    }

    #[test]
    fn a_family_ignores_fast_and_latest_names() {
        let models = vec![
            sol("openai/sol-fast", 2.0, "active"),
            sol("openai/sol-latest", 2.0, "active"),
            sol("openai/sol-1", 1.0, "active"),
        ];
        let (options, warnings) = resolve_one(family("openai/sol"), models);
        assert_eq!(options, ["openai/sol-1#high"]);
        assert_eq!(warnings, []);
    }

    #[test]
    fn newest_members_with_the_same_date_give_a_warning_that_names_them_all() {
        let models = vec![
            sol("openai/sol-c", 2.0, "active"),
            sol("openai/sol-a", 1.0, "active"),
            sol("openai/sol-b", 2.0, "active"),
        ];
        let (options, warnings) = resolve_one(family("openai/sol"), models);
        assert_eq!(options, ["openai/sol-b#high"]);
        let [warning] = &warnings[..] else {
            panic!("expected one warning: {warnings:?}");
        };
        assert_eq!(warning.code, "ambiguous_family");
        for (name, expected) in [("sol-a", false), ("sol-b", true), ("sol-c", true)] {
            assert_eq!(warning.message.contains(name), expected, "{warning:?}");
        }
    }

    #[test]
    fn a_family_without_an_active_member_is_unusable() {
        let models = vec![sol("openai/sol-1", 1.0, "beta")];
        let (options, warnings) = resolve_one(family("openai/sol"), models);
        assert_eq!(options, [""; 0]);
        assert_eq!(warnings[0].code, "unusable_entry");
        assert!(warnings[0].message.contains("active"), "{warnings:?}");
    }

    #[test]
    fn a_pinned_model_can_have_any_status_except_deprecated() {
        for (id, status) in [("openai/sol-1", "beta"), ("openai/sol-latest", "active")] {
            let (options, _) = resolve_one(pinned(id), vec![sol(id, 1.0, status)]);
            assert_eq!(options, [format!("{id}#high")]);
        }
        let models = vec![sol("openai/sol-1", 1.0, "deprecated")];
        let (options, warnings) = resolve_one(pinned("openai/sol-1"), models);
        assert_eq!(options, [""; 0]);
        assert_eq!(warnings[0].code, "unusable_entry");
        assert!(warnings[0].message.contains("deprecated"), "{warnings:?}");
    }

    #[test]
    fn only_the_entries_that_are_needed_must_match() {
        let section = Section {
            sizes: BTreeMap::from([
                (Size::S, vec![family("openai/old")]),
                (Size::M, vec![family("openai/nova"), pinned("openai/old-1")]),
                (Size::L, vec![family("down/old"), family("openai/nova")]),
            ]),
            ignore: Ignore::default(),
        };
        let catalog = catalog();
        let matches = |sizes: &[Size], providers: &[&str]| {
            let resolver = Resolver {
                section: &section,
                catalog: &catalog,
                exclusions: &Exclusions {
                    providers: providers.iter().map(ToString::to_string).collect(),
                    models: Vec::new(),
                },
            };
            resolver.matches_every_entry(sizes)
        };
        assert!(!matches(&[Size::S], &[]));
        assert!(!matches(&[Size::M], &[]));
        assert!(!matches(&[Size::L], &[]));
        assert!(matches(&[Size::L], &["down"]));
        assert!(matches(&[Size::Xl], &[]));
        assert!(!matches(Size::value_variants(), &["down"]));
    }

    #[test]
    fn a_model_without_levels_runs_at_its_default() {
        let section = section(vec![pinned("other/free")]);
        assert_eq!(dispatches(&section, &[], &[]), ["other/free"]);
    }

    #[test]
    fn excluding_a_pinned_model_keeps_other_members_of_its_family() {
        let section = section(vec![pinned("openai/sol-2"), pinned("openai/sol-1")]);
        assert_eq!(
            dispatches(&section, &[], &["openai/sol-2#low"]),
            ["openai/sol-1#high"]
        );
    }

    #[test]
    fn excluding_the_model_of_a_family_skips_the_whole_entry() {
        let section = section(vec![family("openai/nova"), family("other/nova")]);
        assert_eq!(
            dispatches(&section, &[], &["openai/nova-1"]),
            ["other/nova-1#high"]
        );
    }

    #[test]
    fn excluding_a_provider_removes_its_families_and_pinned_models() {
        let section = section(vec![
            family("openai/nova"),
            pinned("openai/sol-1"),
            family("other/nova"),
        ]);
        assert_eq!(
            dispatches(&section, &["openai"], &[]),
            ["other/nova-1#high"]
        );
    }

    #[test]
    fn unassigned_families_are_separate_for_each_provider() {
        let section = section(vec![family("openai/nova")]);
        assert_eq!(
            unassigned(&section),
            ["openai/sol", "other/nova", "other/free"]
        );
    }

    #[test]
    fn a_pinned_model_counts_as_using_its_family() {
        let section = section(vec![pinned("openai/sol-1"), pinned("other/free")]);
        assert_eq!(unassigned(&section), ["openai/nova", "other/nova"]);
    }

    #[test]
    fn the_ignore_list_removes_families_providers_and_models() {
        let mut section = section(vec![]);
        section.ignore.families = vec![name("openai/sol")];
        section.ignore.models = vec![name("openai/nova-1")];
        assert_eq!(unassigned(&section), ["other/nova", "other/free"]);

        section.ignore = Ignore {
            providers: vec!["other".to_owned()],
            ..Ignore::default()
        };
        assert_eq!(unassigned(&section), ["openai/sol", "openai/nova"]);
    }

    #[test]
    fn a_list_gives_each_warning_once() {
        let section = section(vec![family("openai/gone")]);
        let resolver = Resolver {
            section: &section,
            catalog: &catalog(),
            exclusions: &Exclusions::default(),
        };
        let (_, warnings) = resolver.list();
        assert_eq!(codes(&warnings), ["unusable_entry"]);
    }

    #[test]
    fn the_ignore_list_does_not_block_a_family() {
        let mut section = section(vec![family("openai/nova")]);
        section.ignore.families = vec![name("openai/nova")];
        assert_eq!(dispatches(&section, &[], &[]), ["openai/nova-1#high"]);
    }

    #[test]
    fn an_exclusion_that_matches_nothing_in_the_policy_gives_a_warning() {
        let mut section = section(vec![family("openai/nova")]);
        let small = vec![family("other/nova")];
        section.sizes.insert(Size::S, small);

        let (options, warnings) = resolve(&section, &["down"], &["openai/nvoa-1"]);
        assert_eq!(options[0].dispatch, "openai/nova-1#high");
        assert_eq!(codes(&warnings), ["unmatched_exclusion"; 2]);
        assert!(warnings[0].message.contains("down"), "{warnings:?}");
        assert!(
            warnings[1].message.contains("openai/nvoa-1"),
            "{warnings:?}"
        );

        // `other/nova-1` is not in size `l`, but it is in the policy.
        for model in ["openai/nova-1", "openai/nova-1#low", "other/nova-1"] {
            let (_, warnings) = resolve(&section, &[], &[model]);
            assert_eq!(warnings, [], "{model}");
        }
    }

    #[test]
    fn an_unusable_entry_gives_a_warning_and_the_next_one_is_used() {
        let harness = Harness::ClaudeCode;
        let name = |value| Name::parse(harness, value).expect("a valid name");
        let targets = [
            Target::Family(name("opsu")),
            Target::Model(name("claude-opus-5-6")),
            Target::Model(name("opus")),
            Target::Family(name("sonnet")),
        ];
        let entries = targets.map(|target| Entry {
            target,
            effort: BTreeMap::new(),
        });
        let resolver = Resolver {
            section: &section(entries.into()),
            catalog: &Catalog::load(harness, Path::new("unused"), |_| true).unwrap(),
            exclusions: &Exclusions::default(),
        };
        let (options, warnings) = resolver.resolve(Size::L, Effort::High);
        let [option] = &options[..] else {
            panic!("expected one option: {options:?}");
        };
        assert_eq!(option.dispatch, "sonnet");
        assert_eq!(codes(&warnings), ["unusable_entry"; 3]);
        for part in ["opsu", "`l`"] {
            assert!(warnings[0].message.contains(part), "{warnings:?}");
        }
    }

    #[test]
    fn a_repeated_model_is_used_once_and_gives_a_warning() {
        let repeated = Entry {
            effort: BTreeMap::from([(Effort::High, "low".to_owned())]),
            ..pinned("openai/sol-1")
        };
        let section = section(vec![
            pinned("openai/sol-1"),
            family("openai/nova"),
            repeated,
        ]);
        let (options, warnings) = resolve(&section, &[], &[]);
        let options: Vec<_> = options.into_iter().map(|option| option.dispatch).collect();
        assert_eq!(options, ["openai/sol-1#high", "openai/nova-1#high"]);
        assert_eq!(codes(&warnings), ["repeated_model"]);
    }

    #[test]
    fn an_effort_map_with_an_unknown_level_gives_a_warning() {
        let entry = Entry {
            effort: BTreeMap::from([(Effort::High, "ultra".to_owned())]),
            ..family("openai/nova")
        };
        let (options, warnings) = resolve(&section(vec![entry]), &[], &[]);
        assert_eq!(options[0].effort.as_deref(), Some("high"));
        assert_eq!(codes(&warnings), ["unknown_effort_level"]);
        assert!(warnings[0].message.contains("ultra"), "{warnings:?}");
    }
}
