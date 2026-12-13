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

use crate::error::{Error, ParseError, ParseErrorKind};
use error::{IResult, NomError, NomErrorKind};
use nom::{
    branch::alt,
    bytes::complete::{escaped, tag, take},
    character::complete::{alphanumeric1, none_of, one_of, space0, space1},
    combinator::{cut, eof, map, peek, recognize, verify},
    sequence::{delimited, terminated},
};
use spec::CommandSpec;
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

macro_rules! commands {
    (@rest) => { None };
    (@rest $rest:ident) => { Some(ArgKey::$rest) };
    ($(
        $kind:ident($builder:ident) {
            words: [$( $word:ident ),+],
            help: $help:expr,
            args: [$( $arg:ident ),*],
            opts: [$( $opt:ident ),*],
            flags: [$( $flag:ident ),*],
            rest: [$( $rest:ident )?] $(,)?
        }
    ),+ $(,)?) => {
        #[derive(Debug, PartialEq, Clone)]
        pub(crate) enum Command {
            $( $kind($kind), )+
            /// Help for one command, or the command list when `None`.
            Help(Option<Builder>),
        }

        #[derive(Debug, PartialEq, Clone)]
        enum CommandKind {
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
                    args: &[$( ArgKey::$arg, )*],
                    opts: &[$( OptKey::$opt, )*],
                    flags: &[$( OptKey::$flag, )*],
                    rest: commands!(@rest $( $rest )?),
                },
            )+
            CommandSpec {
                kind: CommandKind::Help,
                words: &[CommandKey::Help.completions()],
                help: "Print this help message",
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
            fn parse(input: &str) -> Result<(&str, Self), ()> {
                'main: for spec in COMMANDS {
                    let mut input = input;
                    for aliases in spec.words {
                        input = strip_leading_space(input);
                        input = match parse_literal(input, aliases) {
                            Ok((input, _)) => input,
                            _ => continue 'main,
                        }
                    }
                    return Ok((input, spec.kind.to_owned()));
                }
                Err(())
            }
        }

        #[derive(Debug, PartialEq, Clone)]
        #[allow(clippy::enum_variant_names, reason = "builders go away in the parser refactor")]
        pub(crate) enum Builder {
            $( $builder($builder), )+
        }

        impl Builder {
            fn spec(&self) -> &'static CommandSpec {
                match self {
                    $( Self::$builder(_) => CommandKind::$kind.spec(), )+
                }
            }
            pub(crate) fn opts(&self) -> impl Iterator<Item = &OptKey> {
                let spec = self.spec();
                spec.opts.iter().chain(spec.flags).chain(iter::once(&OptKey::Help))
            }
            pub(crate) fn usage(&self) {
                println!("{}\n", self.spec().help);
                match self {
                    $( Self::$builder(b) => b.usage(), )+
                }
            }
        }
        pub(crate) fn parse_command(input: &str) -> Result<Command, Error> {
            let (rest, kind) = parse_command_kind(input, false).map_err(|_| unknown_command(input))?;
            Ok(match kind {
                $(
                    CommandKind::$kind => {
                        let (builder, help) = parse_subcommand::<$builder>(kind.spec(), rest)
                            .map_err(|e| e.into_parse_error(input))?;
                        if help {
                            Command::Help(Some(Builder::$builder(builder)))
                        } else {
                            Command::$kind($kind::try_from(builder).map_err(|e| locate(e.into(), input))?)
                        }
                    }
                )+
                CommandKind::Help => Command::Help(None),
            })
        }
        /// Print the top-level list of commands.
        pub(crate) fn usage() {
            // TODO: better help message
            println!("\nUSAGE:\n    [COMMAND]\n\nCOMMANDS:");
            for spec in COMMANDS {
                let cmd = spec.words.iter().map(|aliases| aliases[0]).collect::<Vec<_>>().join(" ");
                print!("    {cmd:<22}");
                println!("{}", spec.help);
            }
            println!();
        }
        pub(crate) fn parse_completion(input: &str) -> Result<(Option<Builder>, Option<(&str, Completion)>), Error> {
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
            fn parse<'a>(&'a self, input: &'a str) -> IResult<'a, Self> {
                map(
                    |i| parse_literal(i, self.completions()),
                    |_| self.to_owned(),
                )(input)
            }
        }
    }
}

macro_rules! opt_keys {
    ($($( $key:ident => $lits:expr )+$(,)?)*) => {
        #[derive(Debug, PartialEq, Copy, Clone)]
        pub(crate) enum OptKey {
            Unknown,
            $($( $key, )*)*
        }

        impl OptKey {
            pub(crate) fn completions(&self) -> &'static [&'static str] {
                match &self {
                    OptKey::Unknown => &[],
                    $($( OptKey::$key => &$lits, )*)*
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

macro_rules! command_parsing {
    ($($( $key:ident => [ $($( $subkey:ident )+$(,)?)* ] )+$(,)?)*) => {
        // TODO: HashMap of CommandKey => &[CommandKey]
        const CMDS: &'static [CommandKey] = &[ $($( CommandKey::$key, )*)* ];

        /// Commands that can follow `key`.
        fn sub_commands(key: &CommandKey) -> &'static [CommandKey] {
            match key {
                $($( CommandKey::$key => &[ $($( CommandKey::$subkey, )*)* ], )*)*
                _ => &[],
            }
        }

        fn parse_command_kind(
            input: &str,
            completion: bool,
        ) -> Result<(&str, CommandKind), Option<(&str, Completion)>> {
            let input = strip_leading_space(input);
            // Happy case.
            if let Ok((rest, cmd)) = CommandKind::parse(input) {
                if !(completion && rest.len() == 0) {
                    return Ok((strip_leading_space(rest), cmd));
                }
            }

            // Error case. Figure out what the completion should be.
            if input.len() == 0 {
                return Err(Some((input, Completion::Command(CMDS))));
            }

            let (rest, cmd) = match CMDS.iter().filter_map(|cmd| cmd.parse(input).ok()).next() {
                Some((rest, cmd)) => (rest, cmd),
                None => {
                    return Err(match terminated(word, space1)(input) {
                        Ok(_) => None,
                        _ => Some((input, Completion::Command(CMDS))),
                    })
                }
            };

            let (rest, _) =
                space1(rest).map_err(|_: nom::Err<NomError<_>>| (input, Completion::Command(CMDS)))?;

            let sub_cmds = sub_commands(&cmd);

            Err(match terminated(word, space1)(rest) {
                Ok(_) => None,
                _ => Some((rest, Completion::Command(sub_cmds))),
            })
        }

    }
}

commands!(
    CreateRequest(CreateRequestBuilder) {
        words: [Create, Request],
        help: "Create a named HTTP request",
        args: [Name, Url],
        opts: [Header, Method],
        flags: [],
        rest: [],
    },
    CreateVariable(CreateVariableBuilder) {
        words: [Create, Variable],
        help: "Create a variable for an environment",
        args: [Name],
        opts: [],
        flags: [Secret],
        rest: [EnvVal],
    },
    PrintRequests(PrintRequestsBuilder) {
        words: [Print, Requests],
        help: "Print existing requests in the workspace",
        args: [],
        opts: [],
        flags: [],
        rest: [Filter],
    },
    PrintVariables(PrintVariablesBuilder) {
        words: [Print, Variables],
        help: "Print existing variables in the workspace",
        args: [],
        opts: [],
        flags: [],
        rest: [Filter],
    },
    PrintEnvironments(PrintEnvironmentsBuilder) {
        words: [Print, Environments],
        help: "Print existing environments in the workspace",
        args: [],
        opts: [],
        flags: [],
        rest: [Filter],
    },
    PrintWorkspaces(PrintWorkspacesBuilder) {
        words: [Print, Workspaces],
        help: "Print available workspaces",
        args: [],
        opts: [],
        flags: [],
        rest: [Filter],
    },
    SetEnvironment(SetEnvironmentBuilder) {
        words: [Set, Environment],
        help: "Set the REPL's environment for variable substitution",
        args: [Name],
        opts: [],
        flags: [],
        rest: [],
    },
    SetWorkspace(SetWorkspaceBuilder) {
        words: [Set, Workspace],
        help: "Set the REPL's workspace",
        args: [Name],
        opts: [],
        flags: [],
        rest: [],
    },
    DeleteRequests(DeleteRequestsBuilder) {
        words: [Delete, Requests],
        help: "Delete requests",
        args: [],
        opts: [],
        flags: [],
        rest: [Name],
    },
    DeleteVariables(DeleteVariablesBuilder) {
        words: [Delete, Variables],
        help: "Delete variables",
        args: [],
        opts: [],
        flags: [],
        rest: [Name],
    },
);

command_parsing!(
    Help => [],
    Create => [Request, Variable],
    Print => [Requests, Variables, Environments, Workspaces],
    Set => [Environment, Workspace],
    Delete => [Requests, Variables],
);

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
    Help => ["--help", "-h"],
    Header => ["--header", "-H"],
    Method => ["--method", "-m"],
    Secret => ["--secret", "-s"],
);

#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum ArgKey {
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
    /// Details printed after the spec's one line of help.
    fn usage(&self) {}
}

#[derive(Debug, PartialEq, Clone)]
pub(super) enum Completion {
    Arg(ArgKey),
    OptKey,
    OptValue(OptKey),
    Command(&'static [CommandKey]),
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

/// Error for a line whose command words don't match: walk the words that
/// do, then point at the first one that doesn't.
fn unknown_command(input: &str) -> ParseError {
    let mut cands = CMDS;
    let mut rest = strip_leading_space(input);
    loop {
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (word, after) = rest.split_at(len);
        match cands.iter().find(|key| key.parse(word).is_ok()) {
            Some(key) if !word.is_empty() => {
                cands = sub_commands(key);
                rest = strip_leading_space(after);
            }
            _ => {
                let start = input.len() - rest.len();
                return ParseError::new(ParseErrorKind::UnknownCommand(error::names(cands)), word)
                    .at(start..start + len);
            }
        }
    }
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

fn parse_literal<'a>(input: &'a str, aliases: &'static [&'static str]) -> IResult<'a, &'a str> {
    for alias in aliases.iter().cloned() {
        let result = terminated(tag(alias), eow)(input);
        if result.is_ok() {
            return result;
        }
    }
    Err(nom::Err::Error(NomError::default()))
}

fn parse_subcommand<'a, B>(
    spec: &CommandSpec,
    input: &'a str,
) -> Result<(B, bool), NomError<&'a str>>
where
    B: CmdLineBuilder,
{
    let parser = |i| _parse_subcommand(spec, i, false);
    let (_, (builder, help)): (_, (B, bool)) = map(parser, |(r, _)| r)(input)?;
    Ok((builder, help))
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
        Some(key) => {
            arg_count += 1;
            *key
        }
        _ => spec.rest.unwrap_or(ArgKey::Unknown),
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
    use super::NomError;
    use super::*;

    #[test]
    fn test_print() {
        let print = |i| parse_literal(i, CommandKey::Print.completions());
        assert_eq!(print("print"), Ok(("", "print")));
        assert_eq!(print("get"), Ok(("", "get")));
        assert_eq!(print("show"), Ok(("", "show")));
        assert_eq!(print("p"), Ok(("", "p")));
        assert!(print("gets").is_err());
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
    fn test_create_request() {
        let create_request = |input| {
            parse_subcommand::<CreateRequestBuilder>(CommandKind::CreateRequest.spec(), input)
                .and_then(|(b, _)| b.try_into().map_err(|_| NomError::default()))
        };
        assert_eq!(
            create_request("foo bar"),
            Ok(CreateRequest {
                name: "foo".to_string(),
                url: "bar".to_string(),
                method: None,
                headers: vec![],
                body: None,
            })
        );
        assert_eq!(
            create_request("foo -H yay bar"),
            Ok(CreateRequest {
                name: "foo".to_string(),
                url: "bar".to_string(),
                method: None,
                headers: vec!["yay".to_string()],
                body: None,
            })
        );
        assert_eq!(
            create_request("--method baz -- foo bar"),
            Ok(CreateRequest {
                name: "foo".to_string(),
                url: "bar".to_string(),
                method: Some("baz".to_string()),
                headers: vec![],
                body: None,
            })
        );
        assert_eq!(
            create_request("-- --foo --bar"),
            Ok(CreateRequest {
                name: "--foo".to_string(),
                url: "--bar".to_string(),
                method: None,
                headers: vec![],
                body: None,
            })
        );
        assert!(create_request("foo bar baz").is_err());
        assert!(create_request("--foo --bar").is_err());
        assert!(create_request("--foo").is_err());
        assert!(create_request("foo bar -X").is_err());
        assert!(create_request("foo").is_err());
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
                Completion::Command(&[CommandKey::Request, CommandKey::Variable])
            )))
        );
        assert_eq!(
            parse_command_kind("foo", false),
            Err(Some(("foo", Completion::Command(super::CMDS))))
        );
        assert_eq!(
            parse_command_kind("", false),
            Err(Some(("", Completion::Command(super::CMDS))))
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
