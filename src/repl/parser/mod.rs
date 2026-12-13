#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the old nom parser is only used by tests until section 8 deletes it"
    )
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
use error::{IResult, NomError, NomErrorKind};
use nom::{
    branch::alt,
    bytes::complete::{escaped, tag, take},
    character::complete::{alphanumeric1, none_of, one_of, space0, space1},
    combinator::{cut, eof, map, peek, recognize, verify},
    sequence::{delimited, terminated},
};
use spec::{ArgSpec, CommandSpec};
use std::iter;

pub(super) use create_request::{CreateRequest, CreateRequestBuilder};
pub(super) use create_variable::{CreateVariable, CreateVariableBuilder};
pub(super) use delete_requests::{DeleteRequests, DeleteRequestsBuilder};
pub(super) use delete_variables::{DeleteVariables, DeleteVariablesBuilder};
pub(super) use print_environments::{PrintEnvironments, PrintEnvironmentsBuilder};
pub(super) use print_requests::{PrintRequests, PrintRequestsBuilder};
pub(super) use print_variables::{PrintVariables, PrintVariablesBuilder};
pub(super) use print_workspaces::{PrintWorkspaces, PrintWorkspacesBuilder};
pub(super) use set_environment::{SetEnvironment, SetEnvironmentBuilder};
pub(super) use set_workspace::{SetWorkspace, SetWorkspaceBuilder};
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
        $kind:ident($builder:ident) {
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

        #[derive(Debug, PartialEq, Clone)]
        #[allow(clippy::enum_variant_names, reason = "builders go away in the parser refactor")]
        pub(crate) enum Builder {
            $( $builder($builder), )+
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
        /// The old nom parser's completion, kept only for the smart completers
        /// until they read `Matches`.
        pub(crate) fn old_parse_completion(input: &str) -> Result<(Option<Builder>, Option<(&str, Completion)>), Error> {
            let (rest, kind) = match parse_command_kind(input, true) {
                Ok(ok) => ok,
                Err(err) => return Ok((None, err)),
            };
            Ok(match kind {
                $(
                    CommandKind::$kind => {
                        let (s, (builder, completion)) = parse_subcommand_completion(kind.spec(), rest)
                            .map_err(|e| NomError::from(e).into_parse_error(input))?;
                        (
                            Some(Builder::$builder(builder)),
                            completion.map(|c| (s, c)),
                        )
                    }
                )+
                CommandKind::Help => (None, None),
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
    CreateRequest(CreateRequestBuilder) {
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
    CreateVariable(CreateVariableBuilder) {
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
    PrintRequests(PrintRequestsBuilder) {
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
    PrintVariables(PrintVariablesBuilder) {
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
    PrintEnvironments(PrintEnvironmentsBuilder) {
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
    PrintWorkspaces(PrintWorkspacesBuilder) {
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
    SetEnvironment(SetEnvironmentBuilder) {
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
    SetWorkspace(SetWorkspaceBuilder) {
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
    DeleteRequests(DeleteRequestsBuilder) {
        words: [Delete, Requests],
        help: "Delete requests",
        long_help: "Delete requests by unique name.",
        args: [],
        opts: [],
        flags: [],
        rest: [#[optional] Name: "Unique name of the request to delete"],
    },
    DeleteVariables(DeleteVariablesBuilder) {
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

/// The command words at the start of a line.
struct CommandWords<'a> {
    /// The words that matched, as typed.
    typed: Vec<&'a str>,
    /// The command they name, if they name a whole one.
    spec: Option<&'static CommandSpec>,
    /// The line after the matched words, without leading space.
    rest: &'a str,
}

/// Match words from the start of `input` against `COMMANDS` until they
/// name a command or stop matching.
fn match_command(input: &str) -> CommandWords<'_> {
    let mut typed = Vec::new();
    let mut rest = strip_leading_space(input);
    loop {
        let spec = spec::find(&typed);
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..len];
        let matches = !word.is_empty()
            && spec::next_words(&typed)
                .iter()
                .any(|aliases| aliases.contains(&word));
        if spec.is_some() || !matches {
            return CommandWords { typed, spec, rest };
        }
        typed.push(word);
        rest = strip_leading_space(&rest[len..]);
    }
}

fn parse_command_kind(
    input: &str,
    completion: bool,
) -> Result<(&str, CommandKind), Option<(&str, Completion)>> {
    let m = match_command(input);
    // Completing the last command word itself, e.g. "print var".
    if completion && m.rest.is_empty() && !input.ends_with(char::is_whitespace) {
        if let Some((last, before)) = m.typed.split_last() {
            return Err(Some((last, Completion::Command(spec::next_words(before)))));
        }
    }
    if let Some(spec) = m.spec {
        return Ok((m.rest, spec.kind.clone()));
    }
    // A word that didn't match, followed by more: nothing to complete.
    if m.rest.contains(char::is_whitespace) {
        return Err(None);
    }
    Err(Some((
        m.rest,
        Completion::Command(spec::next_words(&m.typed)),
    )))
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

trait CmdLineBuilder: Default {
    fn add_arg<S: Into<String>>(&mut self, _: ArgKey, arg: S) -> Result<(), NomError<S>> {
        Err(NomError {
            kind: NomErrorKind::InvalidArg,
            word: arg,
        })
    }
    fn add_opt<S: Into<String>>(&mut self, _: OptKey, arg: S) -> Result<(), NomError<S>> {
        Err(NomError {
            kind: NomErrorKind::InvalidArg,
            word: arg,
        })
    }
    fn add_flag<S: Into<String>>(&mut self, _key: OptKey) -> Result<(), NomError<S>> {
        Ok(())
    }
    fn get_completion(&self, kind: Completion) -> Option<Completion> {
        Some(kind)
    }
}

#[derive(Debug, PartialEq, Clone)]
pub(super) enum Completion {
    Arg(ArgKey),
    OptKey,
    OptValue(OptKey),
    /// Aliases for each word that could go here.
    Command(Vec<&'static [&'static str]>),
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

fn parse_subcommand_completion<'a, B>(
    spec: &CommandSpec,
    input: &'a str,
) -> IResult<'a, (B, Option<Completion>)>
where
    B: CmdLineBuilder,
{
    map(|i| _parse_subcommand(spec, i, true), |((b, _), c)| (b, c))(input)
}

fn _parse_subcommand<'a, B>(
    spec: &CommandSpec,
    mut input: &'a str,
    completion: bool,
) -> IResult<'a, ((B, bool), Option<Completion>)>
where
    B: CmdLineBuilder,
{
    let mut builder = B::default();
    let mut double_dash = false;
    let mut arg: &str;
    let err = |e| nom::Err::Error(e);
    let done_parsing = if completion {
        |s: &str| terminated(word, space1)(s).is_err()
    } else {
        |s: &str| s.is_empty()
    };
    let mut arg_count = 0;
    let mut arg_key = || match spec.args.get(arg_count) {
        Some(arg) => {
            arg_count += 1;
            arg.key
        }
        _ => spec.rest.map_or(ArgKey::Unknown, |rest| rest.key),
    };
    'main: loop {
        input = strip_leading_space(input);
        if done_parsing(input) {
            break;
        }
        // We encountered a '--' so everything should be interpreted as an argument.
        if double_dash {
            (input, arg) = word(input)?;
            builder.add_arg(arg_key(), arg).map_err(err)?;
            continue;
        }
        // Check for '--'.
        if let Ok(ret) = eol(input) {
            (input, _) = ret;
            double_dash = true;
            continue;
        }
        // Try to parse the argument as long as it doesn't start with '-'.
        if let Ok(ret) = verify(word, |s: &str| !s.starts_with('-'))(input) {
            (input, arg) = ret;
            builder.add_arg(arg_key(), arg).map_err(err)?;
            continue;
        }
        // Try to parse any options.
        for opt in spec.opts {
            match opt.parse(input) {
                // Successfully parsed the option.
                Ok(ret) => {
                    (input, arg) = ret;
                    let opt = opt.to_owned();
                    if completion && input.is_empty() {
                        let completion = builder.get_completion(Completion::OptValue(opt));
                        return Ok((arg, ((builder, false), completion)));
                    }
                    builder.add_opt(opt, arg).map_err(err)?;
                    continue 'main;
                }
                // Non-recoverable error (e.g. the key parsed but not the value).
                Err(ret @ nom::Err::Failure(_)) if !completion => return Err(ret),
                Err(nom::Err::Failure(err)) if completion => {
                    let completion = builder.get_completion(Completion::OptValue(opt.to_owned()));
                    return Ok((err.word, ((builder, false), completion)));
                }
                // Recoverable error, do nothing and try the next parser.
                _ => (),
            }
        }
        // TODO: Try to parse any flags.
        for flag in spec.flags.iter().chain(iter::once(&OptKey::Help)) {
            match flag.parse_flag(input) {
                // Successfully parsed the flag.
                Ok(_) if !completion && flag == &OptKey::Help => {
                    return Ok(("", ((builder, true), None)));
                }
                Ok(ret) => {
                    (input, arg) = ret;
                    let flag = flag.to_owned();
                    if completion && input.is_empty() {
                        let completion = builder.get_completion(Completion::OptKey);
                        return Ok((arg, ((builder, false), completion)));
                    }
                    builder.add_flag(flag).map_err(err)?;
                    continue 'main;
                }
                // Non-recoverable error (e.g. the key parsed but not the value).
                Err(ret @ nom::Err::Failure(_)) if !completion => return Err(ret),
                Err(nom::Err::Failure(err)) if completion => {
                    let completion = builder.get_completion(Completion::OptKey);
                    return Ok((err.word, ((builder, false), completion)));
                }
                // Recoverable error, do nothing and try the next parser.
                _ => (),
            }
        }
        // Nothing successfully parsed the input, try adding it as an unknown option.
        // TODO: get the key and value from parsing
        (input, arg) = OptKey::Unknown.parse(input)?;
        builder.add_opt(OptKey::Unknown, arg).map_err(err)?;
    }
    if !completion {
        return Ok((input, ((builder, false), None)));
    }
    let completion = match (double_dash, input.starts_with('-')) {
        (true, _) => builder.get_completion(Completion::Arg(arg_key())),
        (_, true) => builder.get_completion(Completion::OptKey),
        (_, false) => builder.get_completion(Completion::Arg(arg_key())),
    };
    Ok((input, ((builder, false), completion)))
}

#[cfg(test)]
mod test {
    use super::create_request::*;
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

    #[test]
    fn test_create_request_complete() {
        let create_request_completion = |input| {
            parse_subcommand_completion::<CreateRequestBuilder>(
                CommandKind::CreateRequest.spec(),
                input,
            )
        };
        assert_eq!(
            create_request_completion("foo"),
            Ok((
                "foo",
                (
                    CreateRequestBuilder {
                        name: None,
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::Arg(ArgKey::Name))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo bar"),
            Ok((
                "bar",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::Arg(ArgKey::Url))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo "),
            Ok((
                "",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::Arg(ArgKey::Url))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo -"),
            Ok((
                "-",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::OptKey)
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo -H f"),
            Ok((
                "f",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::OptValue(OptKey::Header))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo -H "),
            Ok((
                "",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::OptValue(OptKey::Header))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo --he"),
            Ok((
                "--he",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::OptKey)
                ),
            ))
        );
        assert_eq!(
            create_request_completion("-- --foo"),
            Ok((
                "--foo",
                (
                    CreateRequestBuilder {
                        name: None,
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::Arg(ArgKey::Name))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo bar baz"),
            Ok((
                "baz",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: Some("bar".to_string()),
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    None
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo -H bar baz"),
            Ok((
                "baz",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec!["bar".to_string()],
                        body: None,
                    },
                    Some(Completion::Arg(ArgKey::Url))
                ),
            ))
        );
        assert_eq!(
            create_request_completion("foo -H 'bar  "),
            Ok((
                "'bar  ",
                (
                    CreateRequestBuilder {
                        name: Some("foo".to_string()),
                        url: None,
                        method: None,
                        headers: vec![],
                        body: None,
                    },
                    Some(Completion::OptValue(OptKey::Header))
                ),
            ))
        );
        assert!(create_request_completion("foo bar baz ").is_err());
    }

    #[test]
    fn test_parse_command_kind() {
        assert_eq!(
            parse_command_kind("create request foo bar baz", false),
            Ok(("foo bar baz", CommandKind::CreateRequest))
        );
        assert_eq!(
            parse_command_kind("c req foo bar baz", false),
            Ok(("foo bar baz", CommandKind::CreateRequest))
        );
        assert_eq!(
            parse_command_kind("  c   req   foo bar baz", false),
            Ok(("foo bar baz", CommandKind::CreateRequest))
        );
        assert_eq!(
            parse_command_kind("create request ", false),
            Ok(("", CommandKind::CreateRequest))
        );
        assert_eq!(
            parse_command_kind("create request", false),
            Ok(("", CommandKind::CreateRequest))
        );
        assert_eq!(
            parse_command_kind("create req", false),
            Ok(("", CommandKind::CreateRequest))
        );
        assert_eq!(
            parse_command_kind("create foo", false),
            Err(Some((
                "foo",
                Completion::Command(spec::next_words(&["create"]))
            )))
        );
        assert_eq!(
            parse_command_kind("foo", false),
            Err(Some(("foo", Completion::Command(spec::next_words(&[])))))
        );
        assert_eq!(
            parse_command_kind("", false),
            Err(Some(("", Completion::Command(spec::next_words(&[])))))
        );
        assert_eq!(parse_command_kind("create foo ", false), Err(None));
        assert_eq!(parse_command_kind("foo bar", false), Err(None));
        assert_eq!(parse_command_kind("foo ", false), Err(None));
        assert_eq!(
            parse_command_kind("p v", false),
            Ok(("", CommandKind::PrintVariables))
        );
        assert!(matches!(
            parse_command_kind("p v", true),
            Err(Some(("v", _))),
        ));
    }
}
