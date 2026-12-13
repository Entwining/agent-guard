use crate::record::Word;
use std::collections::BTreeMap;

/// Name patterns that cover the files an action handles, each of which
/// matches one of them; `None` is unbounded. Every filter that passed before
/// the action contributes its patterns, so fixed text that identifies a
/// protected name stays checked beside a wider filter.
type Bound = Option<Vec<String>>;

/// What an action handles: the names that bound it, and whether a `-type f`
/// test passed before it, so that no name is a directory to walk below.
#[derive(Clone, Default)]
pub(super) struct Handed {
    pub names: Bound,
    pub files: bool,
}

/// The name bounds a `find` expression places on what it hands on.
pub(super) struct Bounds {
    /// The files each `-exec`-family action receives, by the index of its
    /// action word.
    pub execs: BTreeMap<usize, Handed>,
    /// The names it prints to standard output.
    pub printed: Handed,
    /// What its `-delete` actions remove; `None` without one.
    pub deleted: Option<Handed>,
    /// How many levels below each path it examines at most: the deepest
    /// `-maxdepth`, one more when `-empty` reads a directory's entries.
    /// `None` when nothing bounds it, the depth is not a literal number, or
    /// an action does more than print to standard output.
    pub reach: Option<u32>,
}

/// The names a name filter selects; `None` when the shell fills it in at run
/// time, so it selects unknown names.
pub(super) fn filter_names(filter: &Word) -> Bound {
    if filter.expands || filter.runtime_unknown {
        return None;
    }
    // Every name the filter selects matches the filter itself, so `.env*`
    // bounds a walk by the name it spells even without fixed text after its
    // last wildcard.
    let mut names = crate::filesystem::name_bounds(filter).unwrap_or_default();
    if !names.contains(&filter.text) {
        names.push(filter.text.clone());
    }
    Some(names)
}

/// Bounds for the expression starting at `start`, or `None` when it is empty
/// or uses a primary or syntax this model does not know.
pub(super) fn bounds(args: &[Word], start: usize) -> Option<Bounds> {
    let mut parser = Parser {
        args,
        at: start,
        printed: Vec::new(),
        execs: BTreeMap::new(),
        actions: false,
        deleted: None,
        depth: None,
        empty: false,
        unbounded: false,
    };
    let whole = parser.or(&Handed::default(), 0)?;
    if parser.at != args.len() {
        return None;
    }
    // Without an action, find prints every name the expression accepts.
    let printed = if parser.actions {
        Handed {
            files: parser.printed.iter().all(|handed| handed.files),
            names: parser
                .printed
                .into_iter()
                .map(|handed| handed.names)
                .collect::<Option<Vec<_>>>()
                .map(|bounds| bounds.concat()),
        }
    } else {
        whole
    };
    let reach = parser
        .depth
        .filter(|_| !parser.unbounded)
        .and_then(|depth| depth.checked_add(u32::from(parser.empty)));
    Some(Bounds {
        execs: parser.execs,
        printed,
        deleted: parser.deleted,
        reach,
    })
}

struct Parser<'a> {
    args: &'a [Word],
    at: usize,
    printed: Vec<Handed>,
    execs: BTreeMap<usize, Handed>,
    actions: bool,
    deleted: Option<Handed>,
    depth: Option<u32>,
    empty: bool,
    /// An action does more than print to standard output, or the depth is
    /// not a literal number.
    unbounded: bool,
}

impl Parser<'_> {
    /// The next word, when the shell fixes its text: runtime text could
    /// spell any primary or operator, which this model does not know.
    fn peek(&self) -> Option<&str> {
        self.args.get(self.at).and_then(Word::exact)
    }

    /// A disjunction is bounded only when every branch is, and an action in
    /// one branch learns nothing from the branches that failed before it.
    fn or(&mut self, guard: &Handed, depth: usize) -> Option<Handed> {
        let mut branches = vec![self.and(guard, depth)?];
        while matches!(self.peek(), Some("-o" | "-or")) {
            self.at += 1;
            branches.push(self.and(guard, depth)?);
        }
        Some(Handed {
            files: branches.iter().all(|branch| branch.files),
            names: branches
                .into_iter()
                .map(|branch| branch.names)
                .collect::<Option<Vec<_>>>()
                .map(|bounds| bounds.concat()),
        })
    }

    /// Terms run left to right, so an action is bounded only by the terms
    /// that passed before it, and each term bounds the conjunction.
    fn and(&mut self, guard: &Handed, depth: usize) -> Option<Handed> {
        let mut guard = guard.clone();
        let mut bound = Handed::default();
        let mut terms = 0;
        loop {
            match self.peek() {
                None | Some(")" | "-o" | "-or") => break,
                Some("-a" | "-and") => {
                    self.at += 1;
                    continue;
                }
                _ => {}
            }
            let term = self.unary(&guard, depth)?;
            terms += 1;
            if let Some(names) = term.names {
                bound
                    .names
                    .get_or_insert_with(Vec::new)
                    .extend(names.iter().cloned());
                guard.names.get_or_insert_with(Vec::new).extend(names);
            }
            bound.files |= term.files;
            guard.files |= term.files;
        }
        (terms > 0).then_some(bound)
    }

    fn unary(&mut self, guard: &Handed, depth: usize) -> Option<Handed> {
        if depth > crate::limits::MAX_NESTING {
            return None;
        }
        match self.peek()? {
            "!" | "-not" => {
                self.at += 1;
                self.unary(guard, depth + 1)?;
                Some(Handed::default())
            }
            "(" => {
                self.at += 1;
                let bound = self.or(guard, depth + 1)?;
                (self.peek()? == ")").then(|| self.at += 1)?;
                Some(bound)
            }
            _ => self.primary(guard),
        }
    }

    fn value(&mut self) -> Option<&Word> {
        let value = self.args.get(self.at)?;
        self.at += 1;
        Some(value)
    }

    fn primary(&mut self, guard: &Handed) -> Option<Handed> {
        let index = self.at;
        let primary = self.value()?.exact()?;
        match primary {
            "-name" | "-iname" | "-path" | "-ipath" | "-wholename" | "-iwholename" => {
                return Some(Handed {
                    names: filter_names(self.value()?),
                    files: false,
                });
            }
            "-type" => {
                let kind = self.value()?;
                return Some(Handed {
                    names: None,
                    files: kind.exact() == Some("f"),
                });
            }
            // A format can print any text.
            "-printf" => {
                self.value()?;
                self.actions = true;
                self.printed.push(Handed::default());
            }
            "-fprintf" => {
                self.value()?;
                self.value()?;
                self.actions = true;
                self.unbounded = true;
                self.printed.push(Handed::default());
            }
            "-print" | "-print0" | "-ls" => {
                self.actions = true;
                self.printed.push(guard.clone());
            }
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let end = self.args[self.at..]
                    .iter()
                    .position(|word| matches!(word.exact(), Some(";" | "+")))?;
                self.at += end + 1;
                self.actions = true;
                self.unbounded = true;
                self.execs.insert(index, guard.clone());
                // The command may print anything, such as a file's contents.
                self.printed.push(Handed::default());
            }
            "-delete" => {
                self.actions = true;
                self.unbounded = true;
                self.deleted = Some(match self.deleted.take() {
                    None => guard.clone(),
                    Some(deleted) => Handed {
                        files: deleted.files && guard.files,
                        names: deleted
                            .names
                            .zip(guard.names.clone())
                            .map(|(left, right)| [left, right].concat()),
                    },
                });
            }
            // The named file can be standard output.
            "-fprint" | "-fprint0" | "-fls" => {
                self.value()?;
                self.actions = true;
                self.unbounded = true;
                self.printed.push(guard.clone());
            }
            // BSD find also takes `-depth n`, testing the depth below the root.
            "-depth" => {
                if self.peek().is_some_and(|value| {
                    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
                }) {
                    self.at += 1;
                }
            }
            "-maxdepth" => match self.value()?.exact().and_then(|value| value.parse().ok()) {
                Some(levels) => {
                    self.depth = self.depth.max(Some(levels));
                }
                None => self.unbounded = true,
            },
            "-empty" => self.empty = true,
            "-prune" | "-d" | "-false" | "-true" | "-follow" | "-xdev" | "-x" | "-mount"
            | "-nouser" | "-nogroup" | "-readable" | "-writable" | "-executable" | "-quit" => {}
            "-xtype" | "-mindepth" | "-mtime" | "-mmin" | "-atime" | "-amin" | "-ctime"
            | "-cmin" | "-Btime" | "-Bmin" | "-newer" | "-anewer" | "-cnewer" | "-mnewer"
            | "-size" | "-user" | "-group" | "-uid" | "-gid" | "-perm" | "-links" | "-inum"
            | "-samefile" | "-regex" | "-iregex" | "-regextype" | "-fstype" | "-flags"
            | "-lname" | "-ilname" | "-used" => {
                self.value()?;
            }
            newer if newer.len() == 8 && newer.starts_with("-newer") => {
                self.value()?;
            }
            _ => return None,
        }
        Some(Handed::default())
    }
}
