use super::{ArgKey, CommandKey, OptKey};
use crate::error::Error;
use std::fmt;
use std::ops::Range;

/// A problem with a command line, pointing at the word that caused it.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ParseError {
    pub(crate) kind: ParseErrorKind,
    /// The offending word as typed, or empty when something is missing.
    pub(crate) word: String,
    /// Byte range of `word` in the input line. `None` for checks that run
    /// after parsing and no longer have the line.
    pub(crate) span: Option<Range<usize>>,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into Error::Parse in a later commit")
)]
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum ParseErrorKind {
    /// The word isn't a command here. Holds what would have been valid.
    UnknownCommand(&'static [CommandKey]),
    UnknownOpt,
    MissingValue(OptKey),
    ExtraArg,
    MissingArg(ArgKey),
    UnterminatedQuote,
    /// The value parsed but isn't valid. Holds what was expected.
    InvalidValue(&'static str),
    /// Something the old nom parser can't explain any better.
    Unexpected,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into Error::Parse in a later commit")
)]
impl ParseError {
    pub(crate) fn new(kind: ParseErrorKind, word: impl Into<String>) -> Self {
        Self {
            kind,
            word: word.into(),
            span: None,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = &self.word;
        match &self.kind {
            ParseErrorKind::UnknownCommand(cands) => {
                let cands = cands
                    .iter()
                    .map(|c| c.completions()[0])
                    .collect::<Vec<_>>()
                    .join(", ");
                if word.is_empty() {
                    write!(f, "missing command, expected one of: {cands}")
                } else {
                    write!(f, "unknown command '{word}', expected one of: {cands}")
                }
            }
            ParseErrorKind::UnknownOpt => write!(f, "unknown option '{word}'"),
            ParseErrorKind::MissingValue(opt) => {
                write!(f, "missing value for '{}'", opt.completions()[0])
            }
            ParseErrorKind::ExtraArg => write!(f, "unexpected argument '{word}'"),
            ParseErrorKind::MissingArg(arg) => write!(f, "missing argument {}", arg.label()),
            ParseErrorKind::UnterminatedQuote => write!(f, "unterminated quote: {word}"),
            ParseErrorKind::InvalidValue(expected) => {
                write!(f, "invalid value '{word}', expected {expected}")
            }
            ParseErrorKind::Unexpected if word.is_empty() => write!(f, "unexpected end of line"),
            ParseErrorKind::Unexpected => write!(f, "can't parse '{word}'"),
        }
    }
}

pub(super) type IResult<'a, O> = nom::IResult<&'a str, O, NomError<&'a str>>;

#[derive(Debug, PartialEq, Default)]
pub struct NomError<I> {
    pub kind: NomErrorKind,
    pub word: I,
}

#[derive(Debug, PartialEq, Clone, Default)]
pub enum NomErrorKind {
    #[default]
    Unknown,
    InvalidArg,
    InvalidOpt,
}

impl<I> nom::error::ParseError<I> for NomError<I> {
    fn from_error_kind(input: I, _kind: nom::error::ErrorKind) -> Self {
        Self {
            kind: NomErrorKind::default(),
            word: input,
        }
    }

    fn append(_input: I, _kind: nom::error::ErrorKind, other: Self) -> Self {
        other
    }
}

impl<I> From<NomError<I>> for Error {
    fn from(err: NomError<I>) -> Self {
        match err.kind {
            NomErrorKind::Unknown => Error::Parse("unknown"),
            NomErrorKind::InvalidArg => Error::Parse("invalid argument"),
            NomErrorKind::InvalidOpt => Error::Parse("invalid option"),
        }
    }
}

impl<I: Default> From<nom::Err<NomError<I>>> for NomError<I> {
    fn from(err: nom::Err<NomError<I>>) -> Self {
        match err {
            nom::Err::Error(err) => err,
            nom::Err::Failure(err) => err,
            nom::Err::Incomplete(_) => NomError::default(),
        }
    }
}

impl<I: Default> From<nom::Err<NomError<I>>> for Error {
    fn from(err: nom::Err<NomError<I>>) -> Self {
        let parse_error: NomError<I> = err.into();
        parse_error.into()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn msg(kind: ParseErrorKind, word: &str) -> String {
        ParseError::new(kind, word).to_string()
    }

    #[test]
    fn display() {
        use ParseErrorKind::*;
        let subs = &[CommandKey::Request, CommandKey::Variable];
        assert_eq!(
            msg(UnknownCommand(subs), "foo"),
            "unknown command 'foo', expected one of: request, variable"
        );
        assert_eq!(
            msg(UnknownCommand(subs), ""),
            "missing command, expected one of: request, variable"
        );
        assert_eq!(msg(UnknownOpt, "--bogus"), "unknown option '--bogus'");
        assert_eq!(
            msg(MissingValue(OptKey::Header), ""),
            "missing value for '--header'"
        );
        assert_eq!(msg(ExtraArg, "baz"), "unexpected argument 'baz'");
        assert_eq!(msg(MissingArg(ArgKey::Url), ""), "missing argument <url>");
        assert_eq!(msg(UnterminatedQuote, "'bar"), "unterminated quote: 'bar");
        assert_eq!(
            msg(InvalidValue("KEY: VALUE"), "foo"),
            "invalid value 'foo', expected KEY: VALUE"
        );
        assert_eq!(msg(Unexpected, "-H"), "can't parse '-H'");
        assert_eq!(msg(Unexpected, ""), "unexpected end of line");
    }
}
