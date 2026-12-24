//! Semantic records carried between the shell, target and rule owners.

mod config;
mod gaps;
pub mod stream;

pub use config::{ConfigDir, ConfigVariable, HostFacts};
pub use gaps::{Gap, nonempty_text, union_gaps};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Word {
    pub text: String,
    pub raw: String,
    pub expands: bool,
    pub runtime_unknown: bool,
    pub globs: bool,
    pub shell_matches: bool,
    pub binding_candidates: std::collections::BTreeMap<String, String>,
    // Quoting fixes argv width while the value's repetition count stays unknown.
    pub cardinality_unknown: bool,
    pub field_count_unknown: bool,
    // Every source word up to this one expands to a known number of argv words,
    // so its argv position is exact.
    pub fixed_position: bool,
    pub vars: Vec<String>,
    /// The names in `vars` the word reads only for their length or whether
    /// they are set, as in `${#NAME}` or `${NAME:+word}`, so their values
    /// never reach the word.
    pub measured: Vec<String>,
    pub role: Role,
    pub value: String,
    pub pwd: bool,
    pub cwd_ranges: Vec<std::ops::Range<usize>>,
    pub quoted_ranges: Vec<std::ops::Range<usize>>,
    /// The runs of `text` that only represent runtime bytes the shell has
    /// not fixed, in order; `text` elsewhere is the runtime text.
    pub gaps: Vec<Gap>,
    pub stream: Option<Box<StreamOutput>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamOutput {
    pub value: stream::Flow,
    pub known: Vec<String>,
    pub unknown: bool,
}

impl Word {
    pub fn literal(text: String) -> Self {
        Self {
            raw: text.clone(),
            value: text.clone(),
            text,
            expands: false,
            runtime_unknown: false,
            globs: false,
            shell_matches: false,
            binding_candidates: std::collections::BTreeMap::new(),
            cardinality_unknown: false,
            field_count_unknown: false,
            fixed_position: false,
            vars: Vec::new(),
            measured: Vec::new(),
            role: Role::Arg,
            pwd: false,
            cwd_ranges: Vec::new(),
            quoted_ranges: Vec::new(),
            gaps: Vec::new(),
            stream: None,
        }
    }

    /// Records that the word reads `name`, only for its length or whether it
    /// is set when `measured`.
    pub fn reference(&mut self, name: String, measured: bool) {
        if !measured {
            self.measured.retain(|known| *known != name);
        } else if !self.vars.contains(&name) {
            self.measured.push(name.clone());
        }
        self.vars.push(name);
    }

    /// Stops treating a name as measured once `other`, a fragment of this
    /// word, reads its value; call before taking `other`'s `vars`.
    pub fn merge_measured(&mut self, other: &Self) {
        self.measured
            .retain(|name| !other.exposed_vars().any(|exposed| exposed == name));
    }

    /// The names whose values the word may contain.
    pub fn exposed_vars(&self) -> impl Iterator<Item = &String> {
        self.vars
            .iter()
            .filter(|name| !self.measured.contains(name))
    }
    pub fn as_str(&self) -> &str {
        &self.text
    }
    /// Text derived from this word without a certified transformation:
    /// exact words stay exact, and any unknown run makes all of it unknown.
    pub fn with_text(&self, text: String) -> Self {
        let quoted_ranges = if let Some(start) = self.text.len().checked_sub(text.len())
            && self.text.ends_with(&text)
        {
            self.quoted_ranges
                .iter()
                .filter_map(|range| {
                    let left = range.start.max(start);
                    let right = range.end.min(self.text.len());
                    (left < right).then(|| left - start..right - start)
                })
                .collect()
        } else if text.ends_with(&self.text) {
            let start = text.len() - self.text.len();
            self.quoted_ranges
                .iter()
                .map(|range| range.start + start..range.end + start)
                .collect()
        } else if !self.text.is_empty()
            && let Some(start) = text.find(&self.text)
            && text[start + self.text.len()..].find(&self.text).is_none()
        {
            self.quoted_ranges
                .iter()
                .map(|range| range.start + start..range.end + start)
                .collect()
        } else if let Some(start) = self.text.find(&text)
            && self.text[start + text.len()..].find(&text).is_none()
        {
            self.quoted_ranges
                .iter()
                .filter_map(|range| {
                    let left = range.start.max(start);
                    let right = range.end.min(start + text.len());
                    (left < right).then(|| left - start..right - start)
                })
                .collect()
        } else {
            Vec::new()
        };
        let gaps = if self.unknown().is_empty() {
            Vec::new()
        } else {
            vec![Gap {
                range: 0..text.len(),
                nonempty: false,
            }]
        };
        Self {
            text: text.clone(),
            value: text,
            cwd_ranges: Vec::new(),
            quoted_ranges,
            gaps,
            pwd: false,
            ..self.clone()
        }
    }
    pub(crate) fn reproject_cwd(&mut self, cwd: &str) {
        let old_ranges = self.cwd_ranges.clone();
        let project = |at: usize| {
            let mut changed = at as isize;
            for range in &old_ranges {
                if range.end <= at {
                    changed += cwd.len() as isize - range.len() as isize;
                }
            }
            changed as usize
        };
        for range in &mut self.quoted_ranges {
            *range = project(range.start)..project(range.end);
        }
        for gap in &mut self.gaps {
            gap.range = project(gap.range.start)..project(gap.range.end);
        }
        let mut text = String::new();
        let mut value = String::new();
        let mut cursor = 0;
        for range in &mut self.cwd_ranges {
            text.push_str(&self.text[cursor..range.start]);
            value.push_str(&self.value[cursor..range.start]);
            cursor = range.end;
            let start = text.len();
            text.push_str(cwd);
            value.push_str(cwd);
            *range = start..text.len();
        }
        text.push_str(&self.text[cursor..]);
        value.push_str(&self.value[cursor..]);
        self.text = text;
        self.value = value;
    }
}
impl std::ops::Deref for Word {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}
impl PartialEq<&str> for Word {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}
impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Arg,
    Assign,
    Precommand,
    Wrapper,
    Namespace,
    Program,
    ObservedShellCode,
    Pattern,
    Path,
    PatternFile,
    OptionArg,
    Glob,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
    Heredoc,
    Herestring,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub pattern: Option<String>,
    pub stream: Option<Box<StreamOutput>>,
    pub direction: Direction,
    pub fd: i32,
    pub duplicate: bool,
    pub target: String,
    pub globs: bool,
    pub shell_matches: bool,
    pub expands: bool,
    pub runtime_unknown: bool,
    /// The variables whose values a here-document or here-string carries.
    pub vars: Vec<String>,
}
impl Redirect {
    pub fn from_word(word: Word, direction: Direction, fd: i32, duplicate: bool) -> Self {
        let vars = if matches!(direction, Direction::Heredoc | Direction::Herestring) {
            word.exposed_vars().cloned().collect()
        } else {
            Vec::new()
        };
        Self {
            pattern: (word.globs || word.shell_matches)
                .then(|| crate::filesystem::shell_pattern(&word.text, &word.quoted_ranges)),
            stream: word.stream,
            direction,
            fd,
            duplicate,
            target: word.text,
            globs: word.globs,
            shell_matches: word.shell_matches,
            expands: word.expands,
            runtime_unknown: word.runtime_unknown,
            vars,
        }
    }
}
/// A `find`, `fd` or `rg` run whose printed names an item consumer receives,
/// which its name filters may bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkRun {
    pub program: String,
    pub cwd: String,
    pub args: Vec<Word>,
}
/// Where `xargs` puts the items it reads among the command's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handoff {
    /// After the words, several to a run unless `single`.
    Appended { single: bool },
    /// In place of each occurrence of the `-I` marker, one to a run; a
    /// command without the marker receives none.
    Replaced(String),
    /// In place of the first word that is the `-J` marker, or else after the
    /// words, several to a run unless `single`.
    Inserted { marker: String, single: bool },
}
/// The value an option takes, with the role the option gives it, such as a
/// file a precommand wrapper opens itself (`xargs -a FILE`) or a directory
/// it enters (`env -C DIR`). A wrapper's entries resolve against the
/// directory the entries before them entered, starting from the shell's
/// directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionValue {
    /// The argv word that holds the value, so the value follows the word when
    /// a cwd alternative reprojects it.
    pub index: usize,
    /// The length of the option spelling glued before the value, as in
    /// `--option=` or `-o`.
    pub prefix: usize,
    pub effect: Effect,
}
impl OptionValue {
    pub fn word(&self, argv: &[Word]) -> Word {
        let word = &argv[self.index];
        if self.prefix == 0 {
            word.clone()
        } else {
            word.suffix(self.prefix)
        }
    }
}
/// The directory reached from `shell_cwd` after the directories `files` enter.
pub fn entered(shell_cwd: &str, argv: &[Word], files: &[OptionValue], home: &str) -> String {
    files
        .iter()
        .filter(|file| file.effect == Effect::Enter)
        .fold(shell_cwd.to_owned(), |cwd, file| {
            crate::filesystem::absolute_input(&file.word(argv).text, &cwd, home)
        })
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stdin {
    None,
    Inherited,
    /// A pipe or a redirected file feeds a pipeline stage's standard input.
    Stream,
    /// A pipe feeds an interpreter's standard input with these known texts.
    InterpreterStream(Vec<String>),
    Data(Vec<usize>),
    Shell,
    Code,
}
/// A command's stage in a pipeline of more than one stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PipelineStage {
    /// The source and the offset in it that identify the pipeline.
    pub pipeline: (usize, usize),
    /// The stage's position in the pipeline, from 0.
    pub index: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Recursive,
    Explicit,
    Files,
    Hidden,
    Help,
    Fixed,
    Include,
    Replace,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub function: bool,
    pub argv: Vec<Word>,
    pub redirects: Vec<Redirect>,
    /// The program's directory, after the directories its wrappers enter.
    pub cwd: String,
    /// The directory the shell opens redirections in and runs the first
    /// wrapper from.
    pub shell_cwd: String,
    pub program: Option<usize>,
    pub wrappers: Vec<String>,
    pub wrapper_files: Vec<OptionValue>,
    /// The first word whose role the wrapper grammar cannot prove; every
    /// word from it on keeps the reads of an unknown program's arguments.
    pub unproven: Option<usize>,
    pub shell: bool,
    pub flags: Vec<Flag>,
    /// The walks whose printed names `xargs` hands this command.
    pub items: Option<Vec<WalkRun>>,
    /// Where `xargs` puts the items it hands this command; `None` unless
    /// `xargs` runs it directly.
    pub handoff: Option<Handoff>,
    pub stdin: Stdin,
    pub pipeline: Option<PipelineStage>,
    pub nested: bool,
    /// The shell runs this code here. Rex runs it elsewhere, and stdin to a
    /// named script is inspected conservatively even when it is only data.
    pub in_tool_shell: bool,
    /// Whether the program receives exactly its recorded words and
    /// everything it prints on standard output provably reaches the tool
    /// result or nothing, passing at most through programs that only display
    /// or count text. A program relaxes a check whose
    /// output names what it examined only for a shown command.
    pub shown: bool,
    /// Whether an outer `xargs` may rewrite the words this command was
    /// parsed from, as in `xargs -I{} sh -c 'git log {}'`.
    pub respelled: bool,
}
impl Command {
    pub(crate) fn launches_terminal(&self) -> bool {
        self.wrappers.iter().any(|wrapper| wrapper == "rex")
    }

    /// Whether the program receives exactly the words in `argv`: no `xargs`
    /// adds or replaces any, and every word keeps a known position and
    /// count.
    pub fn exact_argv(&self) -> bool {
        !self.respelled
            && self.handoff.is_none()
            && self.argv.iter().all(|word| {
                word.fixed_position && !word.cardinality_unknown && !word.field_count_unknown
            })
    }

    pub fn unresolved(&self) -> bool {
        self.argv.iter().any(|w| w.expands)
            || self
                .redirects
                .iter()
                .any(|r| matches!(r.direction, Direction::In | Direction::Out) && r.expands)
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub text: String,
    pub cwd: String,
}
#[derive(Debug, Default)]
pub struct Script {
    pub commands: Vec<Command>,
    pub uninspectable: Vec<Fragment>,
    pub parse_failed: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    Read,
    Write,
    Change,
    Name,
    Meta,
    List,
    Enter,
    Use,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Walk {
    None,
    Visible,
    Hidden,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Via {
    Operand,
    Redirect,
    Cwd,
    Scan,
    Tool,
    /// A search glob that filters files below an already checked root.
    Filter,
    /// A file-name bound that alone keeps a walk through hidden directories
    /// from reading every file, so it is checked at any depth.
    Narrow,
    Items,
    Option,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub pattern: Option<String>,
    pub path: String,
    pub unresolved: String,
    pub glob: bool,
    pub glob_hidden: bool,
    pub effect: Effect,
    pub walk: Walk,
    /// Whether a walk enters hidden names; only an adapter whose program
    /// skips them clears it.
    pub walk_hidden: bool,
    pub sends: bool,
    /// Whether the command removes or replaces the entry at this path.
    pub removes: bool,
    /// Whether the command creates an entry at this path.
    pub creates: bool,
    pub expands: bool,
    pub runtime_unknown: bool,
    pub via: Via,
    pub search: bool,
    pub command: Option<usize>,
    pub relocation_destination: Option<std::rc::Rc<Target>>,
    /// For a copy or symbolic link source, the destination below which it
    /// creates an entry under its own name when the destination is a
    /// directory.
    pub entry_destination: Option<std::rc::Rc<Target>>,
    /// For a walk, the basename patterns that bound every file it reads, or
    /// removes when it `removes`; `None` when it reaches any name.
    pub bounds: Option<Vec<String>>,
    /// For a hidden walk, the reads checked for it, one for each name it was
    /// narrowed to; `None` when no name narrows it, so no read is checked. A
    /// consumer that walks below those names keeps these reads although its
    /// `bounds` are cleared.
    pub narrowed: Option<Vec<Target>>,
}

impl Target {
    pub(crate) fn pattern_path(&self) -> std::borrow::Cow<'_, str> {
        match &self.pattern {
            Some(pattern) => {
                std::borrow::Cow::Owned(crate::filesystem::normalize(pattern, "/", "/"))
            }
            None => std::borrow::Cow::Borrowed(&self.path),
        }
    }
    pub fn from_word(
        word: &Word,
        cwd: &str,
        host: HostFacts<'_>,
        effect: Effect,
        walk: Walk,
    ) -> Self {
        let input = if matches!(
            crate::shell::lexer::initial_quote(&word.raw),
            crate::shell::lexer::Quote::Single | crate::shell::lexer::Quote::Double
        ) {
            word.text.clone()
        } else {
            crate::filesystem::expand_home(&word.text, host.home, host.user)
        };
        let input = crate::filesystem::strip_file_url(&input);
        let path = if input.starts_with('/') {
            input.to_owned()
        } else {
            format!("{cwd}/{input}")
        };
        Self {
            pattern: (word.globs || word.shell_matches).then(|| {
                let value =
                    word.with_text(crate::filesystem::strip_file_url(&word.text).to_owned());
                let pattern = crate::filesystem::shell_pattern(&value.text, &value.quoted_ranges);
                let pattern = if matches!(
                    crate::shell::lexer::initial_quote(&word.raw),
                    crate::shell::lexer::Quote::Single | crate::shell::lexer::Quote::Double
                ) {
                    pattern
                } else {
                    crate::filesystem::expand_home(
                        &pattern,
                        &crate::filesystem::literal_shell_pattern(host.home),
                        host.user,
                    )
                };
                crate::filesystem::absolute_pattern(
                    crate::filesystem::strip_file_url(&pattern),
                    cwd,
                )
            }),
            glob: word.globs || word.shell_matches,
            glob_hidden: !word.globs && !word.shell_matches,
            expands: word.expands,
            runtime_unknown: word.runtime_unknown,
            ..Self::new(path, effect, walk, Via::Operand)
        }
    }
    pub fn new(path: String, effect: Effect, walk: Walk, via: Via) -> Self {
        let normalized = crate::filesystem::normalize(&path, "/", "/");
        Self {
            pattern: None,
            unresolved: path,
            path: normalized,
            glob: false,
            glob_hidden: true,
            effect,
            walk,
            walk_hidden: true,
            via,
            expands: false,
            runtime_unknown: false,
            sends: false,
            removes: false,
            creates: false,
            search: false,
            command: None,
            relocation_destination: None,
            entry_destination: None,
            bounds: None,
            narrowed: None,
        }
    }
}

#[cfg(test)]
mod tests;
