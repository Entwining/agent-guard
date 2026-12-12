//! Where each command's standard output provably goes. A check relaxed for a
//! command whose output names what it examined holds only when that output
//! reaches the tool result or nothing; this module proves that once for
//! every such relaxation, and anything it cannot prove keeps the stricter
//! check.

use super::*;
use crate::targets::Intake;

/// Where a descriptor's output provably goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sink {
    /// The tool result, or nothing: `/dev/null` or a closed descriptor.
    Shown,
    /// A pipe whose readers decide.
    Pipe(usize),
    /// A file, a capture, a process, or anything else this model does not
    /// prove.
    Unproven,
}

impl Sink {
    /// Where output goes when it may go to either.
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Shown, sink) | (sink, Self::Shown) => sink,
            (left, right) if left == right => left,
            _ => Self::Unproven,
        }
    }
}

/// An output descriptor: the channel the byte-flow model reads, and where
/// the output provably goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OutputFd {
    pub channel: Option<usize>,
    pub sink: Sink,
}

impl OutputFd {
    pub(super) const UNPROVEN: Self = Self {
        channel: None,
        sink: Sink::Unproven,
    };
}

impl Scope {
    /// Standard output and standard error of the call itself reach the tool
    /// result.
    pub(in crate::shell) fn show_output(&mut self) {
        for fd in [1, 2] {
            Rc::make_mut(&mut self.output_fds).insert(
                fd,
                OutputFd {
                    channel: None,
                    sink: Sink::Shown,
                },
            );
        }
    }

    /// Joins the destinations `other` gives each descriptor, such as those
    /// a bare `exec` left in a branch that rejoins this scope.
    pub(super) fn join_output_sinks(&mut self, other: &Rc<BTreeMap<i32, OutputFd>>) {
        if Rc::ptr_eq(other, &self.output_fds) {
            return;
        }
        let fds = Rc::make_mut(&mut self.output_fds);
        for (fd, output) in other.iter() {
            let entry = fds.entry(*fd).or_insert(OutputFd::UNPROVEN);
            entry.sink = entry.sink.join(output.sink);
        }
    }

    /// Code whose output the shell captures, such as a command
    /// substitution, proves no destination.
    pub(super) fn capture_output(&mut self) {
        for output in Rc::make_mut(&mut self.output_fds).values_mut() {
            output.sink = Sink::Unproven;
        }
    }

    /// Restores the descriptors a command's own redirections changed. A
    /// bare `exec` keeps its redirections for the rest of the shell, as does
    /// one that a function it calls runs; the byte-flow model keeps its
    /// earlier channels.
    pub(super) fn restore_output(
        &mut self,
        prior: Rc<BTreeMap<i32, OutputFd>>,
        redirected: &Rc<BTreeMap<i32, OutputFd>>,
        command: Option<&Command>,
    ) {
        let exec = command.is_some_and(|command| {
            command.program.is_none() && command.wrappers.iter().any(|w| w == "exec")
        });
        let after = std::mem::replace(&mut self.output_fds, prior);
        if exec || !Rc::ptr_eq(&after, redirected) {
            self.join_output_sinks(&after);
        }
    }

    pub(super) fn stdout_sink(&self) -> Sink {
        self.output_fds
            .get(&1)
            .map_or(Sink::Unproven, |output| output.sink)
    }

    /// Applies an output redirection of `fd`: a duplicate takes the
    /// descriptor it copies, `-` closes it, a literal `/dev/null` discards,
    /// and anything else, a file or a process, proves nothing.
    pub(super) fn redirect_output(&mut self, target: &crate::record::Redirect) {
        let source = target
            .duplicate
            .then(|| target.target.trim_end_matches('-').parse::<i32>().ok())
            .flatten();
        let prior = self.output_fds.get(&target.fd).copied();
        let copied = if target.target == crate::shell::PROCESS_OUTPUT {
            // zsh also still writes to the pipe the descriptor had.
            prior.map(|output| OutputFd {
                sink: Sink::Unproven,
                ..output
            })
        } else {
            source.and_then(|fd| self.output_fds.get(&fd).copied())
        };
        let sink = if target.duplicate {
            if target.target == "-" {
                Sink::Shown
            } else {
                copied.map_or(Sink::Unproven, |output| output.sink)
            }
        } else if target.target == "/dev/null" && !target.expands {
            Sink::Shown
        } else {
            Sink::Unproven
        };
        // zsh's MULTIOS writes to every redirection of a descriptor and to
        // the pipe it already had, so a redirection joins the earlier
        // destination rather than replacing it.
        let sink = prior.map_or(sink, |prior| prior.sink.join(sink));
        let fds = Rc::make_mut(&mut self.output_fds);
        fds.insert(
            target.fd,
            OutputFd {
                channel: copied.and_then(|output| output.channel),
                sink,
            },
        );
        if target.duplicate
            && target.target.ends_with('-')
            && let Some(source) = source
        {
            fds.insert(
                source,
                OutputFd {
                    channel: None,
                    sink: Sink::Shown,
                },
            );
        }
    }
}

/// The redirections a command's record keeps: output into a process is
/// already modelled by the process's own records.
/// Whether a wrapper sends the output beyond the shell's descriptors:
/// `script` also copies it into a file, and Rex runs the command in a
/// terminal of its own.
pub(super) fn output_diverted(command: &Command) -> bool {
    command.wrappers.iter().any(|wrapper| wrapper == "rex")
        || command
            .wrapper_files
            .iter()
            .any(|file| file.effect == crate::record::Effect::Write)
}

pub(super) fn recorded(targets: &[crate::record::Redirect]) -> Vec<crate::record::Redirect> {
    targets
        .iter()
        .filter(|target| target.target != crate::shell::PROCESS_OUTPUT)
        .cloned()
        .collect()
}

impl Evaluator<'_, '_> {
    /// Marks each command shown whose output reaches the tool result or
    /// nothing, directly or through pipes whose every reader only displays
    /// what it reads and is shown, or only counts it. A pipe's readers are
    /// emitted after its writers, so one pass from the end decides each
    /// reader before the commands that write to it.
    pub(super) fn resolve_shown(&mut self) {
        let commands = &mut self.output.script.commands;
        for index in (0..commands.len()).rev() {
            let shown = match self.outputs[index] {
                Sink::Shown => true,
                Sink::Unproven => false,
                Sink::Pipe(channel) => self.readers.get(&channel).is_some_and(|readers| {
                    readers.clone().all(|reader| {
                        let record = &commands[reader];
                        match crate::targets::intake(record) {
                            Intake::Reduces => record.exact_argv() && !output_diverted(record),
                            Intake::Passes => record.shown,
                            Intake::Unproven => false,
                        }
                    })
                }),
            };
            let command = &commands[index];
            commands[index].shown = shown && command.exact_argv() && !output_diverted(command);
        }
    }
}
