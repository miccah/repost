//! What a command looks like on the command line, as data. The parser is
//! driven by these specs, so adding a command means adding a spec.

use super::{ArgKey, CommandKind, OptKey, COMMANDS};

/// The shape of one command.
#[derive(Debug)]
pub(super) struct CommandSpec {
    pub(super) kind: CommandKind,
    /// The words that name the command, each with its aliases. The first
    /// alias is the one shown in help.
    pub(super) words: &'static [&'static [&'static str]],
    /// One line for the command list.
    pub(super) help: &'static str,
    /// Positional arguments, in order.
    pub(super) args: &'static [ArgKey],
    /// Options that take a value.
    pub(super) opts: &'static [OptKey],
    /// Options without a value.
    pub(super) flags: &'static [OptKey],
    /// What any arguments after `args` are, or `None` if there can't be
    /// any.
    pub(super) rest: Option<ArgKey>,
}

/// Aliases for each word that can follow `typed`, taken from every command
/// whose first words match it. In `COMMANDS` order, without repeats.
pub(super) fn next_words(typed: &[&str]) -> Vec<&'static [&'static str]> {
    let mut words: Vec<&'static [&'static str]> = Vec::new();
    for spec in COMMANDS {
        if spec.words.len() > typed.len() && starts_with(spec, typed) {
            let next = spec.words[typed.len()];
            if !words.iter().any(|w| w[0] == next[0]) {
                words.push(next);
            }
        }
    }
    words
}

/// The command named by exactly `typed`.
pub(super) fn find(typed: &[&str]) -> Option<&'static CommandSpec> {
    COMMANDS
        .iter()
        .find(|spec| spec.words.len() == typed.len() && starts_with(spec, typed))
}

fn starts_with(spec: &CommandSpec, typed: &[&str]) -> bool {
    typed
        .iter()
        .zip(spec.words)
        .all(|(word, aliases)| aliases.contains(word))
}

#[cfg(test)]
mod test {
    use super::*;

    fn firsts(words: Vec<&[&'static str]>) -> Vec<&'static str> {
        words.iter().map(|w| w[0]).collect()
    }

    #[test]
    fn next_words_by_prefix() {
        assert_eq!(
            firsts(next_words(&[])),
            ["create", "print", "set", "delete", "help"]
        );
        assert_eq!(firsts(next_words(&["c"])), ["request", "variable"]);
        assert_eq!(firsts(next_words(&["rm"])), ["requests", "variables"]);
        assert!(next_words(&["create", "request"]).is_empty());
        assert!(next_words(&["nope"]).is_empty());
    }

    #[test]
    fn find_by_words() {
        let kind = |typed: &[&str]| find(typed).map(|s| s.kind.clone());
        assert_eq!(kind(&["c", "req"]), Some(CommandKind::CreateRequest));
        assert_eq!(kind(&["?"]), Some(CommandKind::Help));
        assert_eq!(kind(&["create"]), None);
    }
}
