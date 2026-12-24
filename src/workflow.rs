use crate::record::Word;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    command: Vec<String>,
    #[serde(default)]
    when: Condition,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Condition {
    #[default]
    Always,
    NoOperand,
    Prefix(String),
}

pub(crate) fn parse(bytes: &[u8]) -> Option<Vec<Rule>> {
    let rules: Vec<Rule> = serde_json::from_slice(bytes).ok()?;
    let valid = |s: &str| !s.is_empty() && !s.contains(char::is_control);
    (rules.len() <= 128
        && rules.iter().all(|rule| {
            matches!(rule.command.first(), Some(program) if !program.contains('/'))
                && rule.command.iter().all(|word| valid(word))
                && !matches!(&rule.when, Condition::Prefix(prefix) if !valid(prefix))
        }))
    .then_some(rules)
}

pub(crate) fn matches<'a>(
    rules: &[Rule],
    program: &str,
    args: &(impl Iterator<Item = &'a Word> + Clone),
) -> bool {
    rules.iter().any(|rule| {
        let [name, tail @ ..] = rule.command.as_slice() else {
            return false;
        };
        let mut args = args.clone();
        if name != program
            || !tail
                .iter()
                .all(|word| args.next().and_then(Word::exact) == Some(word.as_str()))
        {
            return false;
        }
        match &rule.when {
            Condition::Always => true,
            Condition::NoOperand => args.next().is_none(),
            Condition::Prefix(prefix) => args.any(|arg| arg.known_prefix().starts_with(prefix)),
        }
    })
}
