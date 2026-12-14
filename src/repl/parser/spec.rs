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
    /// A paragraph for the command's own help. Wrapped when printed.
    pub(super) long_help: &'static str,
    /// Positional arguments, in order.
    pub(super) args: &'static [ArgSpec],
    /// Options that take a value.
    pub(super) opts: &'static [OptKey],
    /// Options without a value.
    pub(super) flags: &'static [OptKey],
    /// What any arguments after `args` are, or `None` if there can't be
    /// any.
    pub(super) rest: Option<ArgSpec>,
}

/// One positional argument.
#[derive(Debug, Clone, Copy)]
pub(super) struct ArgSpec {
    pub(super) key: ArgKey,
    /// One line for the ARGS section of help.
    pub(super) help: &'static str,
    /// Shown as `<name>` when required and `[name]` when not. Checking it
    /// is up to the command's `TryFrom<Matches>`.
    pub(super) required: bool,
}

impl ArgSpec {
    fn label(&self) -> String {
        let name = self
            .key
            .label()
            .trim_start_matches('<')
            .trim_end_matches('>');
        match self.required {
            true => format!("<{name}>"),
            false => format!("[{name}]"),
        }
    }
}

impl CommandSpec {
    /// The command's help: what it does, how to call it, and what each
    /// part means.
    pub(super) fn usage(&self) -> String {
        let mut out = format!("{}\n\n{}\n", self.help, wrap(self.long_help, 4, 80));

        let words: Vec<_> = self.words.iter().map(|aliases| aliases[0]).collect();
        let mut line = vec![words.join(" ")];
        if !self.opts.is_empty() || !self.flags.is_empty() {
            line.push("[OPTIONS]".to_string());
        }
        line.extend(self.args.iter().map(ArgSpec::label));
        line.extend(self.rest.iter().map(|rest| format!("{}...", rest.label())));
        out += &format!("\nUSAGE:\n    {}\n", line.join(" "));

        let args = self.args.iter().chain(&self.rest);
        let args: Vec<_> = args.map(|a| (a.label(), a.help)).collect();
        out += &section("ARGS", &args);
        let opt = |key: &OptKey, value: bool| {
            let mut names: Vec<_> = key.completions().iter().rev().copied().collect();
            names.sort_by_key(|n| n.len());
            let names = names.join(", ");
            let label = match value {
                true => format!("{names} <{}>", key.completions()[0].trim_start_matches('-')),
                false => names,
            };
            (label, key.help())
        };
        let opts: Vec<_> = self.opts.iter().map(|k| opt(k, true)).collect();
        out += &section("OPTIONS", &opts);
        let flags: Vec<_> = self.flags.iter().map(|k| opt(k, false)).collect();
        out += &section("FLAGS", &flags);
        out
    }
}

/// A help section with its rows' descriptions lined up, or nothing if
/// there are no rows.
fn section(title: &str, rows: &[(String, &str)]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let width = rows.iter().map(|(label, _)| label.len()).max().unwrap_or(0);
    let mut out = format!("\n{title}:\n");
    for (label, help) in rows {
        out += &format!("    {label:<width$}    {help}\n");
    }
    out
}

/// Wrap `text` at `width` columns, indenting every line.
fn wrap(text: &str, indent: usize, width: usize) -> String {
    let pad = " ".repeat(indent);
    let mut lines = vec![pad.clone()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("lines starts non-empty");
        if line.len() > indent && line.len() + 1 + word.len() > width {
            lines.push(format!("{pad}{word}"));
        } else {
            if line.len() > indent {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines.join("\n")
}

/// The top-level list of commands.
pub(super) fn command_list() -> String {
    let mut out = String::from("\nUSAGE:\n    [COMMAND]\n\nCOMMANDS:\n");
    for spec in COMMANDS {
        let words: Vec<_> = spec.words.iter().map(|aliases| aliases[0]).collect();
        out += &format!("    {:<22}{}\n", words.join(" "), spec.help);
    }
    out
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
            ["create", "print", "set", "delete", "run", "help"]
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
