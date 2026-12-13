#![allow(
    dead_code,
    reason = "what's left of the old nom parser is deleted in section 8"
)]

mod create_request;
mod create_variable;
mod delete_requests;
mod delete_variables;
mod error;
mod lex;
mod print_environments;
mod print_requests;
mod print_variables;
mod print_workspaces;
#[cfg(test)]
mod prop_tests;
mod set_environment;
mod set_workspace;
#[cfg(test)]
mod snapshot_tests;
mod spec;
mod walk;

use crate::error::{Error, ParseError, ParseErrorKind};
use error::{IResult, NomError};
use nom::{
    branch::alt,
    bytes::complete::{escaped, tag, take},
    character::complete::{alphanumeric1, none_of, one_of, space0, space1},
    combinator::{cut, eof, peek, recognize, verify},
    sequence::{delimited, terminated},
};
use spec::{ArgSpec, CommandSpec};

pub(super) use create_request::CreateRequest;
pub(super) use create_variable::CreateVariable;
pub(super) use delete_requests::DeleteRequests;
pub(super) use delete_variables::DeleteVariables;
pub(super) use print_environments::PrintEnvironments;
pub(super) use print_requests::PrintRequests;
pub(super) use print_variables::PrintVariables;
pub(super) use print_workspaces::PrintWorkspaces;
pub(super) use set_environment::SetEnvironment;
pub(super) use set_workspace::SetWorkspace;
pub(super) use walk::{Expect, Matches, Parsed};

macro_rules! commands {
    (@required) => { true };
    (@required optional) => { false };
    (@rest) => { None };
    (@rest $(#[$opt:ident])? $rest:ident: $help:literal) => {
        Some(ArgSpec {
            key: ArgKey::$rest,
            help: $help,
            required: commands!(@required $($opt)?),
        })
    };
    ($(
        $kind:ident {
            words: [$( $word:ident ),+],
            help: $help:literal,
            long_help: $long_help:literal,
            args: [$( $(#[$arg_opt:ident])? $arg:ident: $arg_help:literal ),*],
            opts: [$( $opt:ident ),*],
            flags: [$( $flag:ident ),*],
            rest: [$( $rest:tt )*] $(,)?
        }
    ),+ $(,)?) => {
        #[derive(Debug, PartialEq, Clone)]
        pub(crate) enum Command {
            $( $kind($kind), )+
            /// Help for one command, or the command list when `None`.
            Help(Option<CommandKind>),
        }

        #[derive(Debug, PartialEq, Clone)]
        pub(crate) enum CommandKind {
            $( $kind, )+
            Help,
        }

        /// Every command, in the order they're tried and listed.
        const COMMANDS: &[CommandSpec] = &[
            $(
                CommandSpec {
                    kind: CommandKind::$kind,
                    words: &[$( CommandKey::$word.completions(), )+],
                    help: $help,
                    long_help: $long_help,
                    args: &[$(
                        ArgSpec {
                            key: ArgKey::$arg,
                            help: $arg_help,
                            required: commands!(@required $($arg_opt)?),
                        },
                    )*],
                    opts: &[$( OptKey::$opt, )*],
                    flags: &[$( OptKey::$flag, )*],
                    rest: commands!(@rest $( $rest )*),
                },
            )+
            CommandSpec {
                kind: CommandKind::Help,
                words: &[CommandKey::Help.completions()],
                help: "Print this help message",
                long_help: "Print the list of commands. Add --help to any command for help with that command.",
                args: &[],
                opts: &[],
                flags: &[],
                rest: None,
            },
        ];

        impl CommandKind {
            fn spec(&self) -> &'static CommandSpec {
                COMMANDS
                    .iter()
                    .find(|spec| spec.kind == *self)
                    .expect("every command kind has a spec")
            }
            /// Option and flag names the command takes, including `--help`.
            pub(crate) fn options(&self) -> Vec<OptKey> {
                let spec = self.spec();
                let mut keys = [spec.opts, spec.flags].concat();
                keys.push(OptKey::Help);
                keys
            }
        }

        pub(crate) fn parse_command(input: &str) -> Result<Command, Error> {
            let parsed = walk::parse(input);
            let help = parsed.matches.flag(OptKey::Help);
            let mut errors = parsed.errors.into_iter();
            let kind = match (parsed.kind, errors.next()) {
                // Asking for help wins over mistakes in the rest of the line.
                (Some(kind), _) if help => return Ok(Command::Help(Some(kind))),
                (_, Some(err)) => return Err(err.into()),
                (Some(kind), None) => kind,
                (None, None) => {
                    let names = spec::next_words(&[]).iter().map(|w| w[0]).collect();
                    return Err(ParseError::new(ParseErrorKind::UnknownCommand(names), "").into());
                }
            };
            Ok(match kind {
                $(
                    CommandKind::$kind => Command::$kind(
                        $kind::try_from(parsed.matches).map_err(|e| locate(e.into(), input))?,
                    ),
                )+
                CommandKind::Help => Command::Help(None),
            })
        }
    }
}

macro_rules! command_keys {
    ($($( $key:ident => $lits:expr )+$(,)?)*) => {
        #[derive(Debug, PartialEq, Clone)]
        pub(crate) enum CommandKey {
            $($( $key, )*)*
        }
        impl CommandKey {
            pub(crate) const fn completions(&self) -> &'static [&'static str] {
                match self {
                    $($( CommandKey::$key => &$lits, )*)*
                }
            }
        }
    }
}

macro_rules! opt_keys {
    ($( $key:ident => ($lits:expr, $help:literal) ),+ $(,)?) => {
        #[derive(Debug, PartialEq, Copy, Clone)]
        pub(crate) enum OptKey {
            Unknown,
            $( $key, )+
        }

        impl OptKey {
            pub(crate) fn completions(&self) -> &'static [&'static str] {
                match &self {
                    OptKey::Unknown => &[],
                    $( OptKey::$key => &$lits, )+
                }
            }
            /// One line for the OPTIONS or FLAGS section of help.
            pub(crate) fn help(&self) -> &'static str {
                match self {
                    OptKey::Unknown => "",
                    $( OptKey::$key => $help, )+
                }
            }
            fn parse<'a>(&'a self, input: &'a str) -> IResult<'a, &'a str> {
                if *self == OptKey::Unknown {
                    // TODO: Parse value too.
                    return cut(recognize(delimited(
                        alt((tag("--"), tag("-"))),
                        alphanumeric1,
                        eoo,
                    )))(input);
                }
                for variant in self.completions() {
                    if let Ok((rest, _)) = terminated(tag(*variant), eoo)(input) {
                        let (rest, sep) = cut(alt((space1, tag("="))))(rest)?;
                        return match sep {
                            "=" => cut(word)(rest),
                            _ => cut(verify(word, |s: &str| !s.starts_with('-')))(rest),
                        };
                    }
                }
                Err(nom::Err::Error(NomError::default()))
            }
            fn parse_flag<'a>(&'a self, input: &'a str) -> IResult<'a, &'a str> {
                if *self == OptKey::Unknown {
                    return cut(recognize(delimited(
                        alt((tag("--"), tag("-"))),
                        alphanumeric1,
                        eoo,
                    )))(input);
                }
                for variant in self.completions() {
                    let ret = terminated(tag(*variant), eow)(input);
                    if ret.is_ok() {
                        return ret;
                    }
                }
                Err(nom::Err::Error(NomError::default()))
            }
        }
    }
}

commands!(
    CreateRequest {
        words: [Create, Request],
        help: "Create a named HTTP request",
        long_help: "Create a named request to run. Variables may be used in the form \
            {variable} in the URL, headers, and body. If method is not provided, it will \
            be inferred from the name of the request, defaulting to GET.",
        args: [Name: "Name of the request", Url: "HTTP request URL"],
        opts: [Header, Method],
        flags: [],
        rest: [],
    },
    CreateVariable {
        words: [Create, Variable],
        help: "Create a variable for an environment",
        long_help: "Create variables for environments. Names matching those found in \
            requests will be substituted for the value in the current environment. \
            Variables marked as secret will not be printed to the screen.",
        args: [Name: "Name of the variable"],
        opts: [],
        flags: [Secret],
        rest: [EnvVal: "Value for the environment"],
    },
    PrintRequests {
        words: [Print, Requests],
        help: "Print existing requests in the workspace",
        long_help: "Print information about requests in the current workspace. If no \
            filters are provided, all requests are printed. If one or more filters are \
            provided, the output will show requests that match any of the given filters.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Filter: "Print requests matching the filter"],
    },
    PrintVariables {
        words: [Print, Variables],
        help: "Print existing variables in the workspace",
        long_help: "Print information about variables in the current workspace. If no \
            filters are provided, all variables are printed. If one or more filters are \
            provided, the output will show variables that match any of the given filters.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Filter: "Print variables matching the filter"],
    },
    PrintEnvironments {
        words: [Print, Environments],
        help: "Print existing environments in the workspace",
        long_help: "Environments are derived from existing variables. If no filters are \
            provided, all environments are printed. If one or more filters are provided, \
            the output will show environments that match any of the given filters.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Filter: "Print environments matching the filter"],
    },
    PrintWorkspaces {
        words: [Print, Workspaces],
        help: "Print available workspaces",
        long_help: "Print a list of workspaces found in the configured data directory. A \
            workspace is where all requests and variables are stored. If no filters are \
            provided, all workspaces are printed. If one or more filters are provided, the \
            output will show workspaces that match any of the given filters.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Filter: "Print workspaces matching the filter"],
    },
    SetEnvironment {
        words: [Set, Environment],
        help: "Set the REPL's environment for variable substitution",
        long_help: "Environments are derived from existing variables. When the REPL has an \
            environment set, the variables from that environment will be used for request \
            variable substitution.",
        args: [#[optional] Name: "Name of the environment (default: clears environment)"],
        opts: [],
        flags: [],
        rest: [],
    },
    SetWorkspace {
        words: [Set, Workspace],
        help: "Set the REPL's workspace",
        long_help: "A workspace is where all requests and variables are stored and is \
            written to disk for persistence in the configured data directory. The \
            'playground' workspace uses in-memory storage and will be lost when repost \
            exits.",
        args: [#[optional] Name: "Name of the workspace (default: playground)"],
        opts: [],
        flags: [],
        rest: [],
    },
    DeleteRequests {
        words: [Delete, Requests],
        help: "Delete requests",
        long_help: "Delete requests by unique name.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Name: "Unique name of the request to delete"],
    },
    DeleteVariables {
        words: [Delete, Variables],
        help: "Delete variables",
        long_help: "Delete variables across all environments. If an environment is set in \
            the REPL, only variables from that environment will be deleted.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Name: "Name or integer ID of the variable to delete"],
    },
);

/// Walk a line for tab completion. Errors are there too, but completion
/// can ignore them and read the cursor.
pub(crate) fn parse_completion(input: &str) -> Parsed<'_> {
    walk::parse(input)
}

/// Help for `kind`, or the list of commands for `None`.
pub(crate) fn help(kind: Option<&CommandKind>) -> String {
    match kind {
        Some(kind) => kind.spec().usage(),
        None => spec::command_list(),
    }
}

command_keys!(
    Help => ["help", "h", "what", "wut", "?"],
    Create => ["create", "new", "add", "c"],
    Print => ["print", "get", "show", "p"],
    Request => ["request", "req", "r"],
    Requests => ["requests", "request", "reqs", "req", "r"],
    Variable => ["variable", "var", "v"],
    Variables => ["variables", "variable", "vars", "var", "v"],
    Environment => ["environment", "env", "e"],
    Environments => ["environments", "environment", "envs", "env", "e"],
    Workspace => ["workspace", "ws", "w"],
    Workspaces => ["workspaces", "workspace", "ws", "w"],
    Set => ["set", "use", "u"],
    Delete => ["delete", "del", "remove", "rm"],
);

opt_keys!(
    Help => (["--help", "-h"], "Print help"),
    Header => (["--header", "-H"], "HTTP request header, as KEY: VALUE"),
    Method => (["--method", "-m"], "HTTP request method"),
    Secret => (["--secret", "-s"], "Mark this variable as secret"),
);

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum ArgKey {
    /// An argument the command doesn't take.
    Unknown,
    Name,
    Url,
    EnvVal,
    Filter,
}

impl ArgKey {
    /// How the argument is written in usage text.
    fn label(&self) -> &'static str {
        match self {
            Self::Unknown => "<arg>",
            Self::Name => "<name>",
            Self::Url => "<url>",
            Self::EnvVal => "<env>=<value>",
            Self::Filter => "<filter>",
        }
    }
}

fn word(input: &str) -> IResult<'_, &str> {
    // return an error if the input is empty
    take(1_usize)(input)?;

    let esc_single = escaped(none_of("\\'"), '\\', tag("'"));
    let esc_double = escaped(none_of("\\\""), '\\', tag("\""));
    let esc_space = escaped(none_of("\\ \t'\""), '\\', one_of(" \t'\""));
    alt((
        terminated(
            delimited(tag("'"), alt((esc_single, tag(""))), tag("'")),
            eow,
        ),
        terminated(
            delimited(tag("\""), alt((esc_double, tag(""))), tag("\"")),
            eow,
        ),
        terminated(esc_space, eow),
    ))(input)
}

fn eol(input: &str) -> IResult<'_, &str> {
    alt((terminated(tag("--"), eow), eof))(input)
}

fn eow(input: &str) -> IResult<'_, &str> {
    peek(alt((space1, eof)))(input)
}

fn eoo(input: &str) -> IResult<'_, &str> {
    peek(alt((space1, tag("="), eof)))(input)
}

fn strip_leading_space(s: &str) -> &str {
    space0::<_, NomError<&str>>(s)
        .expect("stripping leading whitespace")
        .0
}

/// A required argument wasn't given.
fn missing(arg: ArgKey) -> Error {
    ParseError::new(ParseErrorKind::MissingArg(arg.label()), "").into()
}

/// A value parsed but doesn't have the `expected` shape.
fn invalid(expected: &'static str, word: String) -> Error {
    ParseError::new(ParseErrorKind::InvalidValue(expected), word).into()
}

/// Fill in a span for an error from a check that ran after parsing.
fn locate(err: Error, input: &str) -> Error {
    match err {
        Error::Parse(err) if err.span.is_none() => {
            let span = match err.word.as_str() {
                "" => Some(input.len()..input.len()),
                word => input.find(word).map(|i| i..i + word.len()),
            };
            Error::Parse(ParseError { span, ..err })
        }
        err => err,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// Every error `parse_command` can give, with the text it points at.
    #[test]
    fn error_messages() {
        let cases = [
            (
                "crate",
                "unknown command 'crate', expected one of: create, print, set, delete, help",
                "crate",
            ),
            (
                "c req foo bar --bogus",
                "unknown option '--bogus'",
                "--bogus",
            ),
            ("c req foo bar -H", "missing value for '--header'", "-H"),
            ("c req foo bar baz", "unexpected argument 'baz'", "baz"),
            ("c req foo", "missing argument <url>", ""),
            ("c req foo 'bar", "unterminated quote: 'bar", "'bar"),
            (
                "c req -H nope foo bar",
                "invalid value 'nope', expected KEY: VALUE",
                "nope",
            ),
            (
                "c var foo dev",
                "invalid value 'dev', expected ENV=VALUE",
                "dev",
            ),
        ];
        for (input, message, pointed) in cases {
            let Err(Error::Parse(err)) = parse_command(input) else {
                panic!("{input:?} should fail to parse");
            };
            assert_eq!(err.to_string(), message, "{input:?}");
            let span = err.span.unwrap_or_else(|| panic!("{input:?} has no span"));
            assert_eq!(&input[span], pointed, "{input:?}");
        }
    }

    #[test]
    fn test_header() {
        let tests = &[
            ("-H foo", "foo"),
            ("-H foo", "foo"),
            ("--header foo", "foo"),
            ("-H=foo", "foo"),
            ("--header=foo", "foo"),
            ("--header=--foo", "--foo"),
            ("-H=--foo", "--foo"),
        ];
        let opt_header = |input: &'static str| OptKey::Header.parse(input);
        for (input, expected) in tests {
            assert_eq!(opt_header(input), Ok(("", *expected)));
        }
        assert!(opt_header("-H").is_err());
        assert!(opt_header("--header").is_err());
        assert!(opt_header("--header ").is_err());
        assert!(opt_header("--header=").is_err());
        assert!(opt_header("--header -H").is_err());
        assert!(opt_header("--header --foo").is_err());
        assert!(opt_header("--oops").is_err());
    }
}
