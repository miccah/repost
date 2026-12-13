//! Walk a line's words against `COMMANDS`. It never fails: problems are
//! recorded and the walk keeps going, so execution can report them and
//! completion can ignore them.

#![allow(
    dead_code,
    reason = "execution and completion switch over in sections 6 and 7"
)]

use super::lex::{lex, Token};
use super::spec::{self, CommandSpec};
use super::{ArgKey, CommandKind, OptKey};
use crate::error::{ParseError, ParseErrorKind};

/// What the line gave each part of the command.
#[derive(Debug, Default, PartialEq, Clone)]
pub(super) struct Matches {
    /// Positional arguments in order, with the key each one filled.
    pub(super) args: Vec<(ArgKey, String)>,
    /// Options and their values, in order. Repeats are kept.
    pub(super) opts: Vec<(OptKey, String)>,
    /// Flags, in order.
    pub(super) flags: Vec<OptKey>,
}

/// What could go at the end of the line.
#[derive(Debug, PartialEq, Clone)]
pub(super) enum Expect {
    /// A command word. Holds the aliases for each word that fits.
    Command(Vec<&'static [&'static str]>),
    /// A positional argument. `ArgKey::Unknown` when no more fit.
    Arg(ArgKey),
    /// An option or flag name.
    OptKey,
    /// The value of an option.
    OptValue(OptKey),
}

/// Everything the walk learned about a line.
#[derive(Debug, PartialEq)]
pub(super) struct Parsed<'a> {
    /// The command, when the line names a whole one.
    pub(super) kind: Option<CommandKind>,
    pub(super) matches: Matches,
    /// Problems in the order found. Execution reports the first one.
    pub(super) errors: Vec<ParseError>,
    /// What could go at the end of the line, or `None` if nothing can.
    pub(super) cursor: Option<Expect>,
    /// The word being typed at the end of the line, if any.
    pub(super) cursor_token: Option<Token<'a>>,
}

/// Walk `input` against `COMMANDS`.
pub(super) fn parse(input: &str) -> Parsed<'_> {
    let tokens = lex(input);
    let mut parsed = Parsed {
        kind: None,
        matches: Matches::default(),
        errors: Vec::new(),
        cursor: None,
        cursor_token: tokens.last().filter(|t| !t.closed).cloned(),
    };
    let (spec, _) = command_words(input, &tokens, &mut parsed.errors);
    parsed.kind = spec.map(|s| s.kind.clone());
    parsed
}

/// Match the first tokens against command words until they name a whole
/// command. Returns the command, if any, and how many tokens were command
/// words.
fn command_words(
    input: &str,
    tokens: &[Token<'_>],
    errors: &mut Vec<ParseError>,
) -> (Option<&'static CommandSpec>, usize) {
    let mut i = 0;
    loop {
        let typed: Vec<&str> = tokens[..i].iter().map(|t| t.value.as_ref()).collect();
        if let Some(spec) = spec::find(&typed) {
            return (Some(spec), i);
        }
        let cands = spec::next_words(&typed);
        match tokens.get(i) {
            Some(t)
                if cands
                    .iter()
                    .any(|aliases| aliases.contains(&t.value.as_ref())) =>
            {
                i += 1
            }
            t => {
                let (word, span) = match t {
                    Some(t) => (t.raw, t.span.clone()),
                    None => ("", input.len()..input.len()),
                };
                let names = cands.iter().map(|aliases| aliases[0]).collect();
                let err = ParseError::new(ParseErrorKind::UnknownCommand(names), word);
                errors.push(err.at(span));
                return (None, i);
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn cursor_token_is_the_open_word() {
        assert_eq!(parse("create re").cursor_token.map(|t| t.raw), Some("re"));
        assert_eq!(parse("create re ").cursor_token, None);
        assert_eq!(parse("").cursor_token, None);
    }

    #[test]
    fn command_words() {
        assert_eq!(parse("c  req foo").kind, Some(CommandKind::CreateRequest));
        assert_eq!(parse("?").kind, Some(CommandKind::Help));
        let p = parse("create foo bar");
        assert_eq!(p.kind, None);
        assert_eq!(p.errors[0].word, "foo");
        assert_eq!(p.errors[0].span, Some(7..10));
        assert_eq!(
            p.errors[0].to_string(),
            "unknown command 'foo', expected one of: request, variable"
        );
        let p = parse("print ");
        assert_eq!(p.errors[0].word, "");
        assert_eq!(p.errors[0].span, Some(6..6));
    }
}
