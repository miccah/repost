use super::CommandKey;
use crate::error::{ParseError, ParseErrorKind};
use std::ops::Range;

/// Names to show for a set of command keys: the first alias of each.
pub(super) fn names(keys: &[CommandKey]) -> Vec<&'static str> {
    keys.iter().map(|k| k.completions()[0]).collect()
}

/// Byte range of `word` within `line`, when `word` is a slice of `line`.
pub(super) fn span_in(line: &str, word: &str) -> Option<Range<usize>> {
    let start = (word.as_ptr() as usize).checked_sub(line.as_ptr() as usize)?;
    (start + word.len() <= line.len()).then(|| start..start + word.len())
}

pub(super) type IResult<'a, O> = nom::IResult<&'a str, O, NomError<&'a str>>;

#[derive(Debug, PartialEq, Default)]
pub(super) struct NomError<I> {
    pub(super) kind: NomErrorKind,
    pub(super) word: I,
}

#[derive(Debug, PartialEq, Clone, Default)]
pub(super) enum NomErrorKind {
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

impl NomError<&str> {
    /// Best-effort translation into a [`ParseError`] for `line`, which the
    /// error's word is a slice of. The walker will replace this.
    pub(super) fn into_parse_error(self, line: &str) -> ParseError {
        // nom errors hold the rest of the input, so keep the first word.
        let word = self.word.split_whitespace().next().unwrap_or("");
        let word = match self.word.find(word) {
            Some(i) => &self.word[i..i + word.len()],
            None => &self.word[self.word.len()..],
        };
        let kind = match self.kind {
            NomErrorKind::InvalidOpt => ParseErrorKind::UnknownOpt,
            NomErrorKind::InvalidArg if word.starts_with('-') => ParseErrorKind::UnknownOpt,
            NomErrorKind::InvalidArg => ParseErrorKind::ExtraArg,
            NomErrorKind::Unknown if word.starts_with(['\'', '"']) => {
                ParseErrorKind::UnterminatedQuote
            }
            NomErrorKind::Unknown => ParseErrorKind::Unexpected,
        };
        let err = ParseError::new(kind, word);
        match span_in(line, word) {
            Some(span) => err.at(span),
            None => err,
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
