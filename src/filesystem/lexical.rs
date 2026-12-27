mod stores;

use super::stores::Location;
use super::{CheckError, Protection, glob};
use crate::record::ConfigDir;
use std::collections::BTreeMap;
use std::rc::Rc;

pub(super) const APP_DATA_TREES: &[&str] = &[
    "containers",
    "group containers",
    "mobile documents",
    "cloudstorage",
];

pub(super) struct Sensitive {
    pub pattern: &'static str,
    pub tail: Vec<&'static str>,
    pub witnesses: Vec<String>,
}

pub(super) struct Catalog {
    pub sensitive: Vec<Sensitive>,
    pub directory_suffixes: Vec<String>,
}

pub(super) fn catalog() -> &'static Catalog {
    // Only the immutable protection catalog survives an evaluation.
    static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let sensitive = super::SENSITIVE
            .iter()
            .map(|pattern| {
                let tail: Vec<_> = pattern.trim_start_matches("**/").split('/').collect();
                let witnesses = tail.iter().map(|part| part.replace('*', "x")).collect();
                Sensitive {
                    pattern,
                    tail,
                    witnesses,
                }
            })
            .collect();
        let directory_suffixes = super::SENSITIVE
            .iter()
            .filter_map(|path| {
                path.trim_start_matches("**/")
                    .rsplit_once('/')
                    .map(|(dir, _)| dir)
                    .filter(|dir| !dir.contains('*') && *dir != super::CARGO_STORE)
            })
            .map(|dir| format!("/{dir}"))
            .collect();
        Catalog {
            sensitive,
            directory_suffixes,
        }
    })
}

pub(super) struct Domain {
    pub home: String,
    pub library: String,
    pub library_parts: Rc<[String]>,
    pub roots: Vec<Root>,
    pub broad_witnesses: Vec<String>,
    pub stores: Vec<Location>,
    paths: BTreeMap<String, PathResults>,
    candidates: BTreeMap<String, [Option<Option<Protection>>; 4]>,
}

pub(super) struct Root {
    pub path: String,
    pub parts: Vec<String>,
}

impl Domain {
    pub fn new(home: &str) -> Self {
        let home = super::fold(home);
        let library = format!("{home}/library");
        let roots: Vec<_> = APP_DATA_TREES
            .iter()
            .map(|owner| {
                let path = format!("{library}/{owner}");
                Root {
                    parts: path.split('/').map(str::to_owned).collect(),
                    path,
                }
            })
            .collect();
        let mut broad_witnesses = vec![home.clone(), library.clone()];
        for root in &roots {
            broad_witnesses.push(root.path.clone());
            broad_witnesses.push(format!("{}/x", root.path));
        }
        Self {
            stores: super::stores::defaults(&home)
                .map(|(_, location)| location)
                .collect(),
            home,
            library_parts: library.split('/').map(str::to_owned).collect(),
            library,
            roots,
            broad_witnesses,
            paths: BTreeMap::new(),
            candidates: BTreeMap::new(),
        }
    }
}

pub(super) struct Lexical {
    domains: BTreeMap<String, Domain>,
    matcher: glob::Matcher,
    pub(super) deadline: Option<std::time::Instant>,
    /// Stores the hook's environment names, the directories the consumer
    /// declares, then stores HOME links elsewhere.
    locations: Vec<Location>,
    #[cfg(test)]
    pub candidate_evaluations: usize,
    #[cfg(test)]
    pub path_evaluations: usize,
    #[cfg(test)]
    pub domain_preparations: usize,
    #[cfg(test)]
    pub classified_bytes: usize,
}

#[derive(Default)]
struct PathResults {
    // Outer None means unobserved; Some(None) is a cached public spelling.
    protected: [Option<Option<Protection>>; 4],
    broad: [Option<bool>; 2],
}

impl Lexical {
    pub fn new(
        deadline: Option<std::time::Instant>,
        config_dirs: &[ConfigDir],
        credential_dirs: &[String],
    ) -> Self {
        let mut locations = super::stores::from_environment(config_dirs);
        locations.extend(credential_dirs.iter().map(|dir| Location::declared(dir)));
        Self {
            domains: BTreeMap::new(),
            matcher: glob::Matcher::default(),
            deadline,
            locations,
            #[cfg(test)]
            candidate_evaluations: 0,
            #[cfg(test)]
            path_evaluations: 0,
            #[cfg(test)]
            domain_preparations: 0,
            #[cfg(test)]
            classified_bytes: 0,
        }
    }

    pub fn literal_walk(&mut self, home: &str, resolved_home: Option<&str>) -> LiteralWalk {
        self.prepare(home);
        let home_parts = self.domains[home].library_parts.clone();
        let resolved_parts = resolved_home
            .filter(|resolved| *resolved != home)
            .map(|resolved| {
                self.prepare(resolved);
                self.domains[resolved].library_parts.clone()
            });
        LiteralWalk::new(home_parts, resolved_parts)
    }

    /// Whether a literal path lies in another app's container.
    pub fn appdata(&mut self, path: &str, home: &str) -> bool {
        self.prepare(home);
        LiteralState::path(path, &self.domains[home].library_parts).appdata
    }

    pub fn check_target(
        &mut self,
        target: &crate::record::Target,
        home: &str,
    ) -> Result<Option<Protection>, CheckError> {
        let path = target.pattern_path();
        let Some(root) = target.shell_root.as_deref().filter(|_| target.glob_hidden) else {
            return self.check(&path, home, target.glob, target.glob_hidden);
        };
        // A filter and a shell root can form the same path as a single tool
        // glob. Only the resolver's target cache distinguishes that boundary.
        self.prepare(home);
        let root_depth = root.split('/').count();
        for candidate in glob::alternatives(&path, true)? {
            crate::check_deadline(self.deadline)?;
            let depth = if candidate
                .strip_prefix(root)
                .is_some_and(|s| s.starts_with('/'))
            {
                root_depth
            } else {
                0
            };
            if let Some(kind) = super::lexical_candidate(
                &candidate,
                &self.domains[home],
                &self.locations,
                true,
                true,
                depth,
                &mut self.matcher,
            ) {
                return Ok(Some(kind));
            }
        }
        Ok(None)
    }

    pub fn check(
        &mut self,
        path: &str,
        home: &str,
        patterned: bool,
        hidden: bool,
    ) -> Result<Option<Protection>, CheckError> {
        crate::check_deadline(self.deadline)?;
        let mode = usize::from(patterned) * 2 + usize::from(hidden);
        if let Some(result) = self
            .domains
            .get(home)
            .and_then(|domain| domain.paths.get(path))
            .and_then(|result| result.protected[mode])
        {
            return Ok(result);
        }
        #[cfg(test)]
        {
            self.path_evaluations += 1;
        }
        self.prepare(home);
        let Some(domain) = self.domains.get_mut(home) else {
            unreachable!("prepare inserts the exact HOME domain");
        };
        let mut result = None;
        for candidate in glob::alternatives(path, patterned)? {
            crate::check_deadline(self.deadline)?;
            let candidate_patterned = patterned || candidate != path;
            let mode = usize::from(candidate_patterned) * 2 + usize::from(hidden);
            let kind = if let Some(result) = domain
                .candidates
                .get(candidate.as_str())
                .and_then(|results| results[mode])
            {
                result
            } else {
                #[cfg(test)]
                {
                    self.candidate_evaluations += 1;
                    self.classified_bytes += candidate.len();
                }
                let result = super::lexical_candidate(
                    &candidate,
                    domain,
                    &self.locations,
                    candidate_patterned,
                    hidden,
                    0,
                    &mut self.matcher,
                );
                if let Some(results) = domain.candidates.get_mut(candidate.as_str()) {
                    results[mode] = Some(result);
                } else {
                    let mut results = [None; 4];
                    results[mode] = Some(result);
                    domain.candidates.insert(candidate, results);
                }
                result
            };
            if kind.is_some() {
                result = kind;
                break;
            }
        }
        if let Some(results) = domain.paths.get_mut(path) {
            results.protected[mode] = Some(result);
        } else {
            let mut results = PathResults::default();
            results.protected[mode] = Some(result);
            domain.paths.insert(path.to_owned(), results);
        }
        Ok(result)
    }

    pub fn check_both(
        &mut self,
        path: &str,
        home: &str,
        resolved_home: Option<&str>,
        patterned: bool,
    ) -> Result<Option<Protection>, CheckError> {
        let kind = self.check(path, home, patterned, true)?;
        if kind.is_some() {
            return Ok(kind);
        }
        match resolved_home {
            Some(resolved) if resolved != home => self.check(path, resolved, patterned, true),
            _ => Ok(None),
        }
    }

    pub fn broad(&mut self, path: &str, home: &str, patterned: bool) -> Result<bool, CheckError> {
        crate::check_deadline(self.deadline)?;
        let mode = usize::from(patterned);
        if let Some(result) = self
            .domains
            .get(home)
            .and_then(|domain| domain.paths.get(path))
            .and_then(|result| result.broad[mode])
        {
            return Ok(result);
        }
        self.prepare(home);
        let Some(domain) = self.domains.get_mut(home) else {
            unreachable!("prepare inserts the exact HOME domain");
        };
        let result =
            super::broad_prepared(path, domain, patterned, &mut self.matcher, self.deadline)?;
        if let Some(results) = domain.paths.get_mut(path) {
            results.broad[mode] = Some(result);
        } else {
            let mut results = PathResults::default();
            results.broad[mode] = Some(result);
            domain.paths.insert(path.to_owned(), results);
        }
        Ok(result)
    }

    fn prepare(&mut self, home: &str) {
        if !self.domains.contains_key(home) {
            #[cfg(test)]
            {
                self.domain_preparations += 1;
            }
            self.domains.insert(home.to_owned(), Domain::new(home));
        }
    }
}

/// Whether a folded name is exempt from the environment-file rule because by
/// convention it carries no plaintext values: the age-encrypted `.env.age`, or
/// a template named after the file it seeds with a final `.example` segment,
/// such as `.env.local.example`.
pub(super) fn environment_example(name: &str) -> bool {
    name == ".env.age" || name.starts_with(".env.") && name.ends_with(".example")
}

#[derive(Clone, Copy, Default)]
pub(super) struct LiteralState {
    parts: usize,
    library_mismatch: [bool; 2],
    pub appdata: bool,
    ssh_depth: Option<usize>,
    ssh_private: bool,
    pub environment: bool,
    environment_example: bool,
    /// For each catalog entry, how many leading components of its tail the
    /// path's last components match.
    progress: [u8; super::SENSITIVE.len()],
    pub credential: bool,
}

impl LiteralState {
    pub fn path(path: &str, library: &[String]) -> Self {
        path.split('/').fold(Self::default(), |state, part| {
            state.advance(part, library, None)
        })
    }

    fn advance(mut self, original: &str, home: &[String], resolved: Option<&[String]>) -> Self {
        let part = super::fold(original);
        // Only the Library prefix depends on which spelling of HOME we follow.
        for (mismatch, library) in self
            .library_mismatch
            .iter_mut()
            .zip([Some(home), resolved].into_iter().flatten())
        {
            self.appdata |= !*mismatch
                && self.parts == library.len()
                && APP_DATA_TREES.contains(&part.as_str());
            *mismatch |= library
                .get(self.parts)
                .is_none_or(|expected| *expected != part);
        }
        self.ssh_depth = match self.ssh_depth {
            Some(depth) => Some(depth + 1),
            None => (part == ".ssh").then_some(0),
        };
        self.ssh_private = self
            .ssh_depth
            .is_some_and(|depth| depth > 1 || depth == 1 && !super::ssh_public(original));
        self.environment |= part == ".env" || part.starts_with(".env.");
        self.environment_example = environment_example(&part);
        // A path is a credential from the component that completes a catalog
        // entry onward, so what lies below the match stays protected for
        // callers that judge only the whole path, such as items, filters,
        // patterns and unresolved suffixes.
        for (progress, entry) in self.progress.iter_mut().zip(&catalog().sensitive) {
            let tail = &entry.tail;
            let matched = usize::from(*progress);
            *progress = if matched < tail.len() && glob::component(tail[matched], &part) {
                *progress + 1
            } else if matched == 0 {
                0
            } else {
                u8::from(glob::component(tail[0], &part))
            };
            self.credential |= usize::from(*progress) == tail.len();
        }
        self.parts += 1;
        self
    }

    /// A secret's own protection comes before App Data, because a single named
    /// App Data file may be read while a key or environment file in a
    /// container may not.
    pub fn protection(self) -> Option<Protection> {
        self.secret()
            .or(self.appdata.then_some(Protection::AppData))
    }

    pub fn secret(self) -> Option<Protection> {
        if self.ssh_private {
            Some(Protection::SshPrivate)
        } else if self.environment_example {
            None
        } else if self.environment {
            Some(Protection::Environment)
        } else if self.credential {
            Some(Protection::Credential)
        } else {
            None
        }
    }
}

pub(super) struct LiteralWalk {
    home: Rc<[String]>,
    resolved_home: Option<Rc<[String]>>,
    state: LiteralState,
    ancestors: Vec<LiteralState>,
}

impl LiteralWalk {
    fn new(home: Rc<[String]>, resolved_home: Option<Rc<[String]>>) -> Self {
        let mut walk = Self {
            home,
            resolved_home,
            state: LiteralState::default(),
            ancestors: Vec::new(),
        };
        walk.restart();
        walk
    }

    pub fn restart(&mut self) {
        self.ancestors.clear();
        self.state = self.root();
    }

    fn root(&self) -> LiteralState {
        LiteralState::default().advance("", &self.home, self.resolved_home.as_deref())
    }

    pub fn push(&mut self, part: &str, projected_root: bool) {
        self.ancestors.push(self.state);
        self.state = if projected_root {
            self.root()
        } else {
            self.state
                .advance(part, &self.home, self.resolved_home.as_deref())
        };
    }

    pub fn pop(&mut self) {
        if let Some(parent) = self.ancestors.pop() {
            self.state = parent;
        }
    }

    pub fn protection(&self) -> Option<Protection> {
        self.state.protection()
    }
}

#[cfg(test)]
mod tests;
