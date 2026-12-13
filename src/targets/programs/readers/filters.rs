//! Programs whose standard input is only text to transform or count: nothing
//! they do opens a file, object or URL, or runs a command, that this input
//! names. Output that names what a command examined stays shown when it
//! passes through them; any other program, or an option their grammar does
//! not model, keeps the stricter check.

use super::grammars;
use crate::options::{Grammar, Syntax, bind};
use crate::record::{Effect, Word};
use crate::shell::CommandRecord;

/// What a program does with the text it reads on standard input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Intake {
    /// It may act on what the text names, or store it.
    Unproven,
    /// It prints a selection or transformation of the text.
    Passes,
    /// It prints only counts.
    Reduces,
}

pub(crate) fn intake(command: &CommandRecord) -> Intake {
    let Some(index) = command.program else {
        return Intake::Unproven;
    };
    let Some(program) = command.argv[index].exact() else {
        return Intake::Unproven;
    };
    let name = program.rsplit('/').next().unwrap_or(program);
    let (grammar, intake, counts) = match name {
        "cat" => (&CAT, Intake::Passes, false),
        "head" => (&HEAD, Intake::Passes, true),
        "tail" => (&TAIL, Intake::Passes, true),
        "cut" => (&CUT, Intake::Passes, false),
        "tr" => (&TR, Intake::Passes, false),
        "sort" => (&grammars::SORT, Intake::Passes, false),
        "grep" | "egrep" | "fgrep" => (&GREP, Intake::Passes, true),
        "sed" => (&grammars::SED, Intake::Passes, false),
        "wc" => (&WC, Intake::Reduces, false),
        _ => return Intake::Unproven,
    };
    // `head -20` and `grep -3` spell a count as an option of digits.
    let args = command.argv[index + 1..]
        .iter()
        .filter(|word| {
            !counts
                || !word.exact().is_some_and(|text| {
                    text.strip_prefix('-').is_some_and(|digits| {
                        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
                    })
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    let qualifies = |stops| {
        let binding = bind(&args, &Grammar { stops, ..*grammar });
        binding.unproven.is_none()
            && binding
                .values
                .iter()
                .all(|bound| bound.value.effect == Effect::Name)
            && (name != "sed" || substitutes_only(&args, &binding))
    };
    // macOS stops reading options at the first operand, while GNU builds
    // read them after it too; the call must qualify either way.
    if qualifies(grammar.stops) && qualifies(false) {
        intake
    } else {
        Intake::Unproven
    }
}

/// Whether sed runs one `s` command whose flags neither write a file nor
/// run the pattern space as a command.
fn substitutes_only(args: &[Word], binding: &crate::options::Binding) -> bool {
    let mut scripts = binding
        .values
        .iter()
        .filter(|bound| ["-e", "--expression"].contains(&bound.name))
        .map(|bound| bound.value.word(args));
    let script = match (scripts.next(), scripts.next()) {
        (Some(script), None) => script,
        (None, None) => match binding.operands.first() {
            Some(&index) => args[index].clone(),
            None => return false,
        },
        _ => return false,
    };
    script.exact().is_some_and(substitution)
}

fn substitution(script: &str) -> bool {
    let mut chars = script.chars();
    if chars.next() != Some('s') {
        return false;
    }
    let Some(delimiter) = chars.next().filter(|c| !matches!(c, '\\' | '\n')) else {
        return false;
    };
    let mut parts = 0;
    let mut escaped = false;
    for c in chars.by_ref() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == delimiter {
            parts += 1;
            if parts == 2 {
                break;
            }
        }
    }
    parts == 2 && chars.all(|flag| matches!(flag, 'g' | 'p' | 'i' | 'I' | 'm' | 'M' | '0'..='9'))
}

const CAT: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "AbeEnstTuvl",
    flags: "--show-all --number-nonblank --show-ends --number --squeeze-blank --show-tabs --show-nonprinting --help --version",
    values: &[],
    attached: &[],
    stops: true,
    complete: true,
};

const HEAD: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "qvz",
    flags: "--quiet --silent --verbose --zero-terminated --help --version",
    values: &[("-n --lines -c --bytes", Effect::Name)],
    attached: &[],
    stops: false,
    complete: true,
};

const TAIL: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "fFqrvz",
    flags: "--retry --quiet --silent --verbose --zero-terminated --help --version",
    values: &[(
        "-n --lines -c --bytes -b -s --sleep-interval --pid --max-unchanged-stats",
        Effect::Name,
    )],
    attached: &[("--follow", Effect::Name)],
    stops: true,
    complete: true,
};

const CUT: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "nswz",
    flags: "--complement --only-delimited --zero-terminated --help --version",
    values: &[(
        "-b --bytes -c --characters -f --fields -d --delimiter --output-delimiter",
        Effect::Name,
    )],
    attached: &[],
    stops: false,
    complete: true,
};

const TR: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "Ccdstu",
    flags: "--complement --delete --squeeze-repeats --truncate-set1 --help --version",
    values: &[],
    attached: &[],
    stops: true,
    complete: true,
};

// GNU grep and macOS grep.
const GREP: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "abcEFGHhIiJLlMnOopqRrSsTUuVvwxyZz",
    flags: "--text --byte-offset --count --extended-regexp --fixed-strings --basic-regexp --perl-regexp --with-filename --no-filename --ignore-case --no-ignore-case --files-without-match --files-with-matches --line-number --only-matching --quiet --silent --recursive --dereference-recursive --no-messages --initial-tab --binary --unix-byte-offsets --version --invert-match --word-regexp --line-regexp --null --null-data --line-buffered --bz2decompress --decompress --help",
    values: &[
        (
            "-A --after-context -B --before-context -C --context -e --regexp -m --max-count -d --directories -D --devices --label --binary-files --include --exclude --exclude-dir --include-dir",
            Effect::Name,
        ),
        ("-f --file --exclude-from", Effect::Read),
    ],
    attached: &[("--color --colour", Effect::Name)],
    stops: false,
    complete: true,
};

const WC: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "clmwL",
    flags: "--bytes --chars --lines --words --max-line-length --help --version",
    values: &[("--total", Effect::Name), ("--files0-from", Effect::Read)],
    attached: &[],
    stops: false,
    complete: true,
};
