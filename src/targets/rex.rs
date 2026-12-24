use crate::options::{Grammar, Syntax};
use crate::record::{Effect::Name, Word};

/// Rex's global options that take a value, from `rex kill --help`; `rex kill`
/// and `rex session kill` add none of their own.
const GLOBAL: Grammar = Grammar {
    short: "h",
    flags: "--help",
    ..Grammar::partial(
        Syntax::Clap,
        &[("-S --server -C --client --timeout --color", Name)],
    )
};

pub(super) fn infer(args: &[Word], rules: &[super::Rule], effects: &mut super::Effects) {
    let binding = crate::options::bind(args, &GLOBAL);
    let operands = binding.operands.iter().map(|&index| &args[index]);
    effects.check_workflow(rules, "rex", &operands);
    if !binding.has("-h") && !binding.has("--help") {
        effects.session_kill_by_block_id = killed_by_block_id(operands);
    }
}

// Rex resolves every block: argument as a block ID, never as a session label.
fn killed_by_block_id<'a>(mut operands: impl Iterator<Item = &'a Word>) -> Option<String> {
    let mut command = operands.next()?.exact()?;
    if command == "session" {
        command = operands.next()?.exact()?;
    }
    if command != "kill" {
        return None;
    }
    operands
        .find(|session| session.known_prefix().starts_with("block:"))
        .map(|session| session.text.clone())
}
