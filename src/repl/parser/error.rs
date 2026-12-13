use super::{ArgKey, CommandKey, OptKey};
use crate::error::Error;
use std::ops::Range;

/// A problem with a command line, pointing at the word that caused it.
#[expect(dead_code, reason = "wired into Error::Parse in a later commit")]
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ParseError {
    pub(crate) kind: ParseErrorKind,
    /// The offending word as typed, or empty when something is missing.
    pub(crate) word: String,
    /// Byte range of `word` in the input line. `None` for checks that run
    /// after parsing and no longer have the line.
    pub(crate) span: Option<Range<usize>>,
}

#[expect(dead_code, reason = "wired into Error::Parse in a later commit")]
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
