//! The consumer's credential directory declaration only adds protection, so
//! an agent that changed it could silently drop that protection.

use super::Inspection;
use crate::{
    DenialRule, EffectRecord, Reason, filesystem,
    record::{Effect, Walk},
    targets::Target,
};

/// How a target can change the declaration directory.
#[derive(Clone, Copy)]
enum Declaration {
    Unchanged,
    /// Writing, removing or replacing the named entry changes it only at or
    /// below the directory.
    Entry,
    /// Moving or recursively removing the named entry also takes every
    /// directory below it.
    Tree,
}

impl Declaration {
    /// Removing or moving a declaration that lists no directory drops no
    /// protection, so only writing it or creating an entry at its path, which
    /// can create or damage it, still counts.
    fn of(target: &Target, declares: bool) -> Self {
        if declares
            && (target.effect == Effect::Change || target.removes && target.walk != Walk::None)
        {
            Self::Tree
        } else if target.effect == Effect::Write || target.creates || declares && target.removes {
            Self::Entry
        } else {
            Self::Unchanged
        }
    }
}

impl Inspection<'_> {
    /// Refuses a change to the consumer's credential directory declaration,
    /// which would drop the protection it adds, at a target's lexical path,
    /// the path its links resolve to, or the paths its pattern expands to.
    /// A removal that name bounds narrow takes a declaration path only when
    /// a bound names it.
    pub(super) fn declaration(&mut self, named: &Target, resolved: &Target, written: &str) {
        let paths = [named.path.as_str(), resolved.path.as_str()];
        let patterns: Vec<_> = [named, resolved]
            .into_iter()
            .filter(|target| target.glob)
            .map(Target::pattern_path)
            .collect();
        // A path filter's bound spells a path rather than the name it removes.
        // The find adapter spells one written from the search root as an
        // absolute pattern, matched against the whole path; any other leaves
        // the walk unbounded.
        let bounds = named.bounds.as_deref().filter(|names| {
            !names
                .iter()
                .any(|name| name.contains('/') && !name.starts_with('/'))
        });
        let below = |declared: &str| {
            paths.iter().any(|path| filesystem::within(path, declared))
                || patterns
                    .iter()
                    .any(|pattern| filesystem::expands_to(pattern, declared))
        };
        let above = |declared: &str| {
            bounds.as_ref().is_none_or(|names| {
                names.iter().any(|name| {
                    if name.starts_with('/') {
                        filesystem::matches_path(name, declared)
                    } else {
                        filesystem::names_entry(name, declared)
                    }
                })
            }) && (paths.iter().any(|path| filesystem::within(declared, path))
                || patterns.iter().any(|pattern| {
                    std::iter::successors(Some(declared), |path| {
                        path.rsplit_once('/').map(|(parent, _)| parent)
                    })
                    .any(|path| filesystem::expands_to(pattern, path))
                }))
        };
        // A moved, copied or linked entry also lands below a destination
        // directory under its own name. Landing at a declaration path creates
        // it; landing above one replaces what holds it, which drops protection
        // only while the declaration lists a directory.
        let landed = named
            .relocation_destination
            .as_ref()
            .or(named.entry_destination.as_ref())
            .filter(|destination| !named.glob && !destination.glob)
            .map(|destination| {
                let path = named.path.trim_end_matches('/');
                let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
                format!("{}/{name}", destination.path.trim_end_matches('/'))
            });
        let declares = !self.context.credential_dirs.is_empty();
        let declaration = Declaration::of(named, declares);
        let changes = self.declaration_paths.iter().any(|declared| {
            landed.as_deref().is_some_and(|landed| {
                filesystem::within(landed, declared)
                    || declares && filesystem::within(declared, landed)
            }) || match declaration {
                Declaration::Unchanged => false,
                Declaration::Entry => below(declared),
                Declaration::Tree => below(declared) || above(declared),
            }
        });
        if changes {
            self.effect(EffectRecord::DeclarationChange);
            self.denial.get_or_insert_with(|| Reason {
                effect: "change the credential directory declaration".into(),
                rule: DenialRule::Declaration,
                trigger: Some(written.to_owned()),
            });
        }
    }
}
