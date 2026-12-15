use std::fmt;
use std::ops::Range;

/// Result type used throughout `repost`.
pub type Result<T> = std::result::Result<T, Error>;

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("DbError: {0}")]
    Db(#[from] sqlx::Error),

    #[error("JSONError: {0}")]
    Json(#[from] serde_json::Error),

    #[error("InvalidBodyKind: {0}")]
    InvalidBodyKind(String),

    #[error("MissingBodyKind")]
    MissingBodyKind,

    #[error("UTF-8 Error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),

    #[error("InvalidMethod: {0}")]
    InvalidMethod(#[from] http::method::InvalidMethod),

    #[error("ConfigError: Non-UTF-8 data directory found")]
    ConfigDataToStr,

    #[error("IOError: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTPError: {0}")]
    Http(#[from] reqwest::Error),

    #[error("no request with name: '{0}'")]
    RequestNotFound(String),

    #[error("no variable has environment: '{0}'")]
    EnvironmentNotFound(String),

    #[error("'{0}' doesn't stand for a secret value of '{1}'")]
    SecretNotFound(String, String),

    #[error("no value in this environment for: {0}")]
    MissingVariables(String),

    #[error("could not read '{0}': {1}")]
    ReadFile(String, #[source] std::io::Error),

    #[error("ReadlineError: {0}")]
    Readline(#[from] rustyline::error::ReadlineError),

    #[error("{0}")]
    Parse(#[from] ParseError),

    #[error("Infallible")]
    Infallible(#[from] std::convert::Infallible),
}

/// A problem with a command line, pointing at the word that caused it.
///
/// It lives here rather than in the parser, with names instead of parser
/// keys, so this module stays at the bottom of the dependency graph.
#[derive(Debug, PartialEq, Clone)]
pub struct ParseError {
    pub(crate) kind: ParseErrorKind,
    /// The offending word as typed, or empty when something is missing.
    pub(crate) word: String,
    /// Byte range of `word` in the input line. `None` for checks that run
    /// after parsing and no longer have the line.
    pub(crate) span: Option<Range<usize>>,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum ParseErrorKind {
    /// The word isn't a command here. Holds what would have been valid.
    UnknownCommand(Vec<&'static str>),
    UnknownOpt,
    /// Holds the option's name, e.g. `--header`.
    MissingValue(&'static str),
    ExtraArg,
    /// Holds the argument's label, e.g. `<url>`.
    MissingArg(&'static str),
    UnterminatedQuote,
    /// The value parsed but isn't valid. Holds what was expected.
    InvalidValue(&'static str),
}

impl ParseError {
    pub(crate) fn new(kind: ParseErrorKind, word: impl Into<String>) -> Self {
        Self {
            kind,
            word: word.into(),
            span: None,
        }
    }

    pub(crate) fn at(mut self, span: Range<usize>) -> Self {
        self.span = Some(span);
        self
    }
}

impl std::error::Error for ParseError {}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = &self.word;
        match &self.kind {
            ParseErrorKind::UnknownCommand(cands) => {
                let cands = cands.join(", ");
                if word.is_empty() {
                    write!(f, "missing command, expected one of: {cands}")
                } else {
                    write!(f, "unknown command '{word}', expected one of: {cands}")
                }
            }
            ParseErrorKind::UnknownOpt => write!(f, "unknown option '{word}'"),
            ParseErrorKind::MissingValue(opt) => write!(f, "missing value for '{opt}'"),
            ParseErrorKind::ExtraArg => write!(f, "unexpected argument '{word}'"),
            ParseErrorKind::MissingArg(arg) => write!(f, "missing argument {arg}"),
            ParseErrorKind::UnterminatedQuote => write!(f, "unterminated quote: {word}"),
            ParseErrorKind::InvalidValue(expected) => {
                write!(f, "invalid value '{word}', expected {expected}")
            }
        }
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
        let subs = || vec!["request", "variable"];
        assert_eq!(
            msg(UnknownCommand(subs()), "foo"),
            "unknown command 'foo', expected one of: request, variable"
        );
        assert_eq!(
            msg(UnknownCommand(subs()), ""),
            "missing command, expected one of: request, variable"
        );
        assert_eq!(msg(UnknownOpt, "--bogus"), "unknown option '--bogus'");
        assert_eq!(
            msg(MissingValue("--header"), ""),
            "missing value for '--header'"
        );
        assert_eq!(msg(ExtraArg, "baz"), "unexpected argument 'baz'");
        assert_eq!(msg(MissingArg("<url>"), ""), "missing argument <url>");
        assert_eq!(msg(UnterminatedQuote, "'bar"), "unterminated quote: 'bar");
        assert_eq!(
            msg(InvalidValue("KEY: VALUE"), "foo"),
            "invalid value 'foo', expected KEY: VALUE"
        );
    }
}
