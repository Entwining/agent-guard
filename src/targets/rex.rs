use crate::options::{Grammar, Syntax};
use crate::record::{Effect::Name, Word};

/// Rex's global options that take a value, from `rex kill --help`; `rex kill`
/// and `rex session kill` add none of their own.
const KILL: Grammar = Grammar {
    short: "h",
    flags: "--help",
    ..Grammar::partial(
        Syntax::Clap,
        &[("-S --server -C --client --timeout --color", Name)],
    )
};

/// The first block ID among the sessions `rex kill` or `rex session kill`
/// ends. Rex reads every session argument that starts with `block:` as a
/// block ID, never as a label, and resolves it to the session that holds the
/// block.
pub(super) fn killed_by_block_id(args: &[Word]) -> Option<String> {
    let binding = crate::options::bind(args, &KILL);
    if binding.has("-h") || binding.has("--help") {
        return None;
    }
    let mut operands = binding.operands.iter().map(|&index| &args[index]);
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
