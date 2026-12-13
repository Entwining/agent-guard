use super::component;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub(in crate::filesystem) struct Matcher {
    components: BTreeMap<String, BTreeMap<String, bool>>,
    #[cfg(test)]
    pub(in crate::filesystem) component_evaluations: usize,
    #[cfg(test)]
    pub(in crate::filesystem) component_queries: usize,
    #[cfg(test)]
    pub(super) path_states: usize,
    #[cfg(test)]
    pub(in crate::filesystem) path_splits: usize,
}

impl Matcher {
    pub(in crate::filesystem) fn component(&mut self, pattern: &str, subject: &str) -> bool {
        #[cfg(test)]
        {
            self.component_queries += 1;
        }
        if let Some(result) = self
            .components
            .get(pattern)
            .and_then(|subjects| subjects.get(subject))
        {
            return *result;
        }
        #[cfg(test)]
        {
            self.component_evaluations += 1;
        }
        let result = component(pattern, subject);
        if let Some(subjects) = self.components.get_mut(pattern) {
            subjects.insert(subject.into(), result);
        } else {
            self.components
                .insert(pattern.into(), BTreeMap::from([(subject.into(), result)]));
        }
        result
    }

    pub(in crate::filesystem) fn visible_component(
        &mut self,
        pattern: &str,
        subject: &str,
        hidden: bool,
    ) -> bool {
        (hidden
            || !subject.starts_with('.')
            || pattern.starts_with('.')
            || pattern.starts_with("\\."))
            && self.component(pattern, subject)
    }

    pub(in crate::filesystem) fn identifies_component(
        &mut self,
        pattern: &str,
        protected: &str,
    ) -> bool {
        let fixed = pattern.trim_matches(['*', '?']);
        !fixed.is_empty()
            && (self.component(protected, fixed)
                || self.component(fixed, protected.trim_matches('*')))
    }

    pub(in crate::filesystem) fn path(&mut self, pattern: &str, subject: &str) -> bool {
        self.visible_path(pattern, subject, true)
    }

    /// Whether a pattern matches a path whose dot components it reaches
    /// only when `hidden` or by spelling the dot.
    pub(in crate::filesystem) fn visible_path(
        &mut self,
        pattern: &str,
        subject: &str,
        hidden: bool,
    ) -> bool {
        match self.path_checked(pattern, subject, hidden, None) {
            Ok(result) => result,
            Err(_) => unreachable!("a match without a deadline cannot expire"),
        }
    }

    pub(in crate::filesystem) fn path_checked(
        &mut self,
        pattern: &str,
        subject: &str,
        hidden: bool,
        deadline: Option<std::time::Instant>,
    ) -> Result<bool, crate::CheckError> {
        crate::check_deadline(deadline)?;
        // Classifying one pattern compares it with every store file and
        // catalog entry, and their last names rarely match; the cached
        // component decides that before either path is split.
        let pattern_last = last_component(pattern);
        if pattern_last != "**" && !self.component(pattern_last, last_component(subject)) {
            return Ok(false);
        }
        #[cfg(test)]
        {
            self.path_splits += 1;
        }
        let p: Vec<_> = pattern.split('/').collect();
        let s: Vec<_> = subject.split('/').collect();
        if p.iter().filter(|part| **part != "**").count() > s.len() {
            return Ok(false);
        }
        let mut pending = vec![(0, 0)];
        let mut seen = HashSet::new();
        while let Some((i, j)) = pending.pop() {
            crate::check_deadline(deadline)?;
            if !seen.insert((i, j)) {
                continue;
            }
            #[cfg(test)]
            {
                self.path_states += 1;
            }
            if i == p.len() {
                if j == s.len() {
                    return Ok(true);
                }
                continue;
            }
            if p[i] == "**" {
                pending.push((i + 1, j));
                if j < s.len() && (hidden || !s[j].starts_with('.')) {
                    pending.push((i, j + 1));
                }
            } else if j < s.len() && self.visible_component(p[i], s[j], hidden) {
                pending.push((i + 1, j + 1));
            }
        }
        Ok(false)
    }
}

fn last_component(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, last)| last)
}
