//! Walk a line's words against `COMMANDS`. It never fails: problems are
//! recorded and the walk keeps going, so execution can report them and
//! completion can ignore them.

use super::lex::{lex, Token};
use super::spec::{self, CommandSpec};
use super::{ArgKey, CommandKind, OptKey};
use crate::error::{ParseError, ParseErrorKind};
use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

/// What the line gave each part of the command.
#[derive(Default, PartialEq, Clone)]
pub(crate) struct Matches {
    /// Positional arguments in order, with the key each one filled.
    pub(crate) args: Vec<(ArgKey, String)>,
    /// Options and their values, in order. Repeats are kept.
    pub(crate) opts: Vec<(OptKey, String)>,
    /// Flags, in order.
    pub(crate) flags: Vec<OptKey>,
    /// Where each of `args` was typed.
    arg_spans: Vec<Range<usize>>,
    /// Where each of `opts`' values was typed.
    opt_spans: Vec<Range<usize>>,
}

/// Spans are left out: they're noise in snapshots and test failures.
impl fmt::Debug for Matches {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Matches")
            .field("args", &self.args)
            .field("opts", &self.opts)
            .field("flags", &self.flags)
            .finish()
    }
}

impl Matches {
    fn push_arg(&mut self, key: ArgKey, value: impl Into<String>, span: Range<usize>) {
        self.args.push((key, value.into()));
        self.arg_spans.push(span);
    }

    fn push_opt(&mut self, key: OptKey, value: impl Into<String>, span: Range<usize>) {
        self.opts.push((key, value.into()));
        self.opt_spans.push(span);
    }

    /// Where the `n`th value for positional `key` was typed.
    pub(crate) fn arg_span(&self, key: ArgKey, n: usize) -> Option<Range<usize>> {
        nth_span(&self.args, &self.arg_spans, key, n)
    }

    /// Where the `n`th value for option `key` was typed.
    pub(crate) fn opt_span(&self, key: OptKey, n: usize) -> Option<Range<usize>> {
        nth_span(&self.opts, &self.opt_spans, key, n)
    }

    /// The first value given for positional `key`.
    pub(crate) fn arg(&self, key: ArgKey) -> Option<String> {
        self.arg_values(key).into_iter().next()
    }

    /// Every value given for positional `key`, in order.
    pub(crate) fn arg_values(&self, key: ArgKey) -> Vec<String> {
        values(&self.args, key)
    }

    /// The last value given for option `key`.
    pub(crate) fn opt(&self, key: OptKey) -> Option<String> {
        self.opt_values(key).pop()
    }

    /// Every value given for option `key`, in order.
    pub(crate) fn opt_values(&self, key: OptKey) -> Vec<String> {
        values(&self.opts, key)
    }

    /// Whether flag `key` was given.
    pub(crate) fn flag(&self, key: OptKey) -> bool {
        self.flags.contains(&key)
    }
}

fn values<K: PartialEq>(pairs: &[(K, String)], key: K) -> Vec<String> {
    pairs
        .iter()
        .filter(|(k, _)| *k == key)
        .map(|(_, v)| v.clone())
        .collect()
}

fn nth_span<K: PartialEq>(
    pairs: &[(K, String)],
    spans: &[Range<usize>],
    key: K,
    n: usize,
) -> Option<Range<usize>> {
    pairs
        .iter()
        .zip(spans)
        .filter(|((k, _), _)| *k == key)
        .nth(n)
        .map(|(_, span)| span.clone())
}

/// What could go at the end of the line.
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Expect {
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
pub(crate) struct Parsed<'a> {
    /// The command, when the line names a whole one.
    pub(crate) kind: Option<CommandKind>,
    pub(crate) matches: Matches,
    /// Problems in the order found. Execution reports the first one.
    pub(crate) errors: Vec<ParseError>,
    /// What could go at the end of the line, or `None` if nothing can.
    pub(crate) cursor: Option<Expect>,
    /// The word being typed at the end of the line, if any.
    pub(crate) cursor_token: Option<Token<'a>>,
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
    let (spec, n) = command_words(input, &tokens, &mut parsed.errors);
    parsed.kind = spec.map(|s| s.kind.clone());
    let typed: Vec<&str> = tokens[..n].iter().map(|t| t.value.as_ref()).collect();
    // Index of the word being typed, if the line doesn't end in whitespace.
    let open = parsed.cursor_token.as_ref().map(|_| tokens.len() - 1);

    parsed.cursor = match (spec, open) {
        // Finishing a command word, like "print var".
        (_, Some(i)) if i < n => Some(Expect::Command(spec::next_words(&typed[..i]))),
        // The words so far don't name a command.
        (None, _) if open.unwrap_or(tokens.len()) == n => {
            Some(Expect::Command(spec::next_words(&typed)))
        }
        (None, _) => None,
        (Some(spec), _) => {
            let mut walk = Walk::new(spec);
            for token in &tokens[n..] {
                walk.step(token, &mut parsed);
            }
            let cursor = walk.cursor(open.is_some(), &mut parsed.cursor_token);
            walk.finish(&mut parsed);
            Some(cursor)
        }
    };
    parsed
}

/// What a word after the command words turned out to be.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    Arg(ArgKey),
    OptKey,
    OptValue(OptKey),
    DoubleDash,
}

/// State while walking the words after the command words.
struct Walk {
    spec: &'static CommandSpec,
    /// Positional args seen so far.
    args: usize,
    /// An option whose value is the next word, with where it was typed.
    pending: Option<(OptKey, String, Range<usize>)>,
    /// Whether `--` was seen, making every later word positional.
    double_dash: bool,
    /// What the last word was.
    last: Option<Role>,
}

impl Walk {
    fn new(spec: &'static CommandSpec) -> Self {
        Self {
            spec,
            args: 0,
            pending: None,
            double_dash: false,
            last: None,
        }
    }

    fn step(&mut self, token: &Token<'_>, parsed: &mut Parsed<'_>) {
        if token.unterminated {
            let err = ParseError::new(ParseErrorKind::UnterminatedQuote, token.raw);
            parsed.errors.push(err.at(token.span.clone()));
        }
        let role = self.role(token, parsed);
        self.last = Some(role);
    }

    /// What could go at the end of the line, given whether the last word is
    /// still being typed. For `--opt=val` the cursor token is narrowed to
    /// the value.
    fn cursor(&self, open: bool, token: &mut Option<Token<'_>>) -> Expect {
        if !open {
            return match &self.pending {
                Some((opt, ..)) => Expect::OptValue(*opt),
                None => Expect::Arg(self.peek_arg()),
            };
        }
        match self.last {
            Some(Role::Arg(key)) => Expect::Arg(key),
            Some(Role::OptValue(opt)) => {
                if let Some(t) = token.as_mut() {
                    narrow_to_value(t);
                }
                Expect::OptValue(opt)
            }
            Some(Role::OptKey | Role::DoubleDash) | None => Expect::OptKey,
        }
    }

    /// Record anything left hanging at the end of the line.
    fn finish(&mut self, parsed: &mut Parsed<'_>) {
        if let Some(pending) = self.pending.take() {
            parsed.errors.push(missing_value(pending));
        }
    }

    fn role(&mut self, token: &Token<'_>, parsed: &mut Parsed<'_>) -> Role {
        let is_opt = !self.double_dash && token.raw.starts_with('-');
        if let Some(pending) = self.pending.take() {
            if !is_opt {
                let opt = pending.0;
                parsed
                    .matches
                    .push_opt(opt, token.value.as_ref(), token.span.clone());
                return Role::OptValue(opt);
            }
            // Values can't look like options unless given with `=`.
            parsed.errors.push(missing_value(pending));
        }
        if is_opt {
            if token.raw == "--" {
                self.double_dash = true;
                return Role::DoubleDash;
            }
            return self.option(token, parsed);
        }
        let key = self.next_arg();
        if key == ArgKey::Unknown {
            let err = ParseError::new(ParseErrorKind::ExtraArg, token.raw);
            parsed.errors.push(err.at(token.span.clone()));
        } else {
            parsed
                .matches
                .push_arg(key, token.value.as_ref(), token.span.clone());
        }
        Role::Arg(key)
    }

    /// Handle a word that starts with `-`.
    fn option(&mut self, token: &Token<'_>, parsed: &mut Parsed<'_>) -> Role {
        let (name, value) = match token.value.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (token.value.as_ref(), None),
        };
        // Where the name and value were typed, for errors.
        let raw_name = token.raw.split('=').next().unwrap_or(token.raw);
        let name_span = token.span.start..token.span.start + raw_name.len();
        let value_span = (name_span.end + 1).min(token.span.end)..token.span.end;

        if let Some(opt) = find_opt(self.spec.opts, name) {
            return match value {
                Some(value) => {
                    parsed.matches.push_opt(opt, value, value_span.clone());
                    Role::OptValue(opt)
                }
                None => {
                    self.pending = Some((opt, raw_name.to_string(), name_span));
                    Role::OptKey
                }
            };
        }
        if let Some(flag) = find_opt(&self.flags(), name) {
            parsed.matches.flags.push(flag);
            if value.is_some() {
                let word = &token.raw[value_span.start - token.span.start..];
                let err = ParseError::new(ParseErrorKind::ExtraArg, word);
                parsed.errors.push(err.at(value_span));
            }
            return Role::OptKey;
        }
        let err = ParseError::new(ParseErrorKind::UnknownOpt, raw_name);
        parsed.errors.push(err.at(name_span));
        Role::OptKey
    }

    /// The key for the next positional arg, counting it as taken.
    fn next_arg(&mut self) -> ArgKey {
        let key = self.peek_arg();
        self.args += 1;
        key
    }

    /// The key the next positional arg would fill.
    fn peek_arg(&self) -> ArgKey {
        match self.spec.args.get(self.args) {
            Some(arg) => arg.key,
            None => self.spec.rest.map_or(ArgKey::Unknown, |rest| rest.key),
        }
    }

    /// Flags the command takes, plus `--help`.
    fn flags(&self) -> Vec<OptKey> {
        let mut flags = self.spec.flags.to_vec();
        flags.push(OptKey::Help);
        flags
    }
}

/// Turn a `--opt=val` token into just its `val` part. Leaves a token
/// that's only a value alone.
fn narrow_to_value(token: &mut Token<'_>) {
    if !token.raw.starts_with('-') {
        return;
    }
    let (Some(raw_eq), Some((_, value))) = (token.raw.find('='), token.value.split_once('='))
    else {
        return;
    };
    token.value = Cow::Owned(value.to_string());
    token.raw = &token.raw[raw_eq + 1..];
    token.span.start += raw_eq + 1;
}

/// An option was given with no value after it.
fn missing_value((opt, raw, span): (OptKey, String, Range<usize>)) -> ParseError {
    ParseError::new(ParseErrorKind::MissingValue(opt.completions()[0]), raw).at(span)
}

/// The option in `keys` that `name` is an alias of.
fn find_opt(keys: &[OptKey], name: &str) -> Option<OptKey> {
    keys.iter()
        .find(|key| key.completions().contains(&name))
        .copied()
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

    fn arg(key: ArgKey, value: &str) -> (ArgKey, String) {
        (key, value.to_string())
    }

    fn opt(key: OptKey, value: &str) -> (OptKey, String) {
        (key, value.to_string())
    }

    #[test]
    fn args_and_opts() {
        let p = parse("create request -H 'a: b' --method=POST foo -- -bar");
        assert_eq!(p.errors, []);
        assert_eq!(
            p.matches.args,
            [arg(ArgKey::Name, "foo"), arg(ArgKey::Url, "-bar")]
        );
        assert_eq!(
            p.matches.opts,
            [opt(OptKey::Header, "a: b"), opt(OptKey::Method, "POST")]
        );

        let p = parse("c var --secret foo prod=1 -s dev=2");
        assert_eq!(p.matches.flags, [OptKey::Secret, OptKey::Secret]);
        assert_eq!(
            p.matches.args,
            [
                arg(ArgKey::Name, "foo"),
                arg(ArgKey::EnvVal, "prod=1"),
                arg(ArgKey::EnvVal, "dev=2")
            ]
        );

        assert_eq!(
            parse("delete requests --help").matches.flags,
            [OptKey::Help]
        );
    }

    /// Each error as "message @ span".
    fn errors(input: &str) -> Vec<String> {
        parse(input)
            .errors
            .iter()
            .map(|e| format!("{e} @ {:?}", e.span))
            .collect()
    }

    #[test]
    fn errors_keep_walking() {
        assert_eq!(
            errors("c req foo bar baz --bogus -H"),
            [
                "unexpected argument 'baz' @ Some(14..17)",
                "unknown option '--bogus' @ Some(18..25)",
                "missing value for '--header' @ Some(26..28)",
            ]
        );
        assert_eq!(
            errors("c req -H --x foo"),
            [
                "missing value for '--header' @ Some(6..8)",
                "unknown option '--x' @ Some(9..12)",
            ]
        );
        assert_eq!(
            errors("c var -s=1 foo --foo-bar=2"),
            [
                "unexpected argument '1' @ Some(9..10)",
                "unknown option '--foo-bar' @ Some(15..24)",
            ]
        );
        assert_eq!(
            errors("c req foo 'bar"),
            ["unterminated quote: 'bar @ Some(10..14)"]
        );
        // The walk still collects everything around the errors.
        let p = parse("c req --bogus foo -H 'a: b' bar baz");
        assert_eq!(p.matches.args.len(), 2);
        assert_eq!(p.matches.opts, [opt(OptKey::Header, "a: b")]);
    }

    /// The cursor and the word under it.
    fn cursor(input: &str) -> (Option<Expect>, Option<&str>) {
        let p = parse(input);
        (p.cursor, p.cursor_token.map(|t| t.raw))
    }

    fn cmd(typed: &[&str]) -> Option<Expect> {
        Some(Expect::Command(spec::next_words(typed)))
    }

    #[test]
    fn cursor_in_command_words() {
        assert_eq!(cursor(""), (cmd(&[]), None));
        assert_eq!(cursor("cr"), (cmd(&[]), Some("cr")));
        assert_eq!(cursor("create"), (cmd(&[]), Some("create")));
        assert_eq!(cursor("create "), (cmd(&["create"]), None));
        assert_eq!(cursor("p v"), (cmd(&["p"]), Some("v")));
        assert_eq!(cursor("create foo"), (cmd(&["create"]), Some("foo")));
        assert_eq!(cursor("create foo "), (None, None));
        assert_eq!(cursor("foo bar"), (None, Some("bar")));
    }

    #[test]
    fn cursor_in_args() {
        use Expect::{Arg, OptValue};
        let opt_key = Some(Expect::OptKey);
        let c = |input| cursor(input);
        assert_eq!(c("c req "), (Some(Arg(ArgKey::Name)), None));
        assert_eq!(c("c req fo"), (Some(Arg(ArgKey::Name)), Some("fo")));
        assert_eq!(c("c req foo "), (Some(Arg(ArgKey::Url)), None));
        assert_eq!(c("c req foo bar "), (Some(Arg(ArgKey::Unknown)), None));
        assert_eq!(c("c req foo -"), (opt_key.clone(), Some("-")));
        assert_eq!(c("c req foo --he"), (opt_key.clone(), Some("--he")));
        assert_eq!(c("c req foo -H"), (opt_key.clone(), Some("-H")));
        assert_eq!(c("c req foo -H "), (Some(OptValue(OptKey::Header)), None));
        assert_eq!(
            c("c req foo -H 'Cont"),
            (Some(OptValue(OptKey::Header)), Some("'Cont"))
        );
        assert_eq!(
            c("c req foo --method=PO"),
            (Some(OptValue(OptKey::Method)), Some("PO"))
        );
        assert_eq!(c("c req -- -"), (Some(Arg(ArgKey::Name)), Some("-")));
        assert_eq!(c("c var foo "), (Some(Arg(ArgKey::EnvVal)), None));
    }

    /// Ported from the old parser's `test_parse_command_kind`. The old
    /// "rest of the line" is now the args in `Matches`.
    #[test]
    fn ported_command_kind() {
        for input in [
            "create request foo bar",
            "c req foo bar",
            "  c   req   foo bar",
        ] {
            let p = parse(input);
            assert_eq!(p.kind, Some(CommandKind::CreateRequest), "{input:?}");
            assert_eq!(p.matches.args.len(), 2, "{input:?}");
        }
        for input in ["create request ", "create request", "create req"] {
            assert_eq!(parse(input).kind, Some(CommandKind::CreateRequest));
        }
        assert_eq!(cursor("create foo"), (cmd(&["create"]), Some("foo")));
        assert_eq!(cursor("foo"), (cmd(&[]), Some("foo")));
        assert_eq!(cursor(""), (cmd(&[]), None));
        for input in ["create foo ", "foo bar", "foo "] {
            let p = parse(input);
            assert_eq!((p.kind, p.cursor), (None, None), "{input:?}");
            assert_eq!(p.errors.len(), 1, "{input:?}");
        }
        // Executing "p v" runs it, completing it finishes the word "v".
        assert_eq!(parse("p v").kind, Some(CommandKind::PrintVariables));
        assert_eq!(cursor("p v"), (cmd(&["p"]), Some("v")));
    }

    /// Ported from the old parser's `test_create_request_complete`. One
    /// change on purpose: the word under the cursor is in `Matches` too,
    /// since execution needs it.
    #[test]
    fn ported_create_request_complete() {
        use Expect::{Arg, OptValue};
        let opt_key = Some(Expect::OptKey);
        let check = |line: &str, args: &[(ArgKey, &str)], headers: &[&str], expect| {
            let input = format!("create request {line}");
            let p = parse(&input);
            let got: Vec<_> = p
                .matches
                .args
                .iter()
                .map(|(k, v)| (*k, v.as_str()))
                .collect();
            assert_eq!(got, args, "{line:?}");
            let got: Vec<_> = p.matches.opts.iter().map(|(_, v)| v.as_str()).collect();
            assert_eq!(got, headers, "{line:?}");
            assert_eq!(p.cursor, expect, "{line:?}");
        };
        let name = |v| (ArgKey::Name, v);
        let url = |v| (ArgKey::Url, v);
        check("foo", &[name("foo")], &[], Some(Arg(ArgKey::Name)));
        check(
            "foo bar",
            &[name("foo"), url("bar")],
            &[],
            Some(Arg(ArgKey::Url)),
        );
        check("foo ", &[name("foo")], &[], Some(Arg(ArgKey::Url)));
        check("foo -", &[name("foo")], &[], opt_key.clone());
        check(
            "foo -H f",
            &[name("foo")],
            &["f"],
            Some(OptValue(OptKey::Header)),
        );
        check(
            "foo -H ",
            &[name("foo")],
            &[],
            Some(OptValue(OptKey::Header)),
        );
        check("foo --he", &[name("foo")], &[], opt_key);
        check("-- --foo", &[name("--foo")], &[], Some(Arg(ArgKey::Name)));
        check(
            "foo bar baz",
            &[name("foo"), url("bar")],
            &[],
            Some(Arg(ArgKey::Unknown)),
        );
        check(
            "foo -H bar baz",
            &[name("foo"), url("baz")],
            &["bar"],
            Some(Arg(ArgKey::Url)),
        );
        check(
            "foo -H 'bar  ",
            &[name("foo")],
            &["bar  "],
            Some(OptValue(OptKey::Header)),
        );
        // This used to be an error with no completion at all.
        check(
            "foo bar baz ",
            &[name("foo"), url("bar")],
            &[],
            Some(Arg(ArgKey::Unknown)),
        );
    }

    #[test]
    fn error_earlier_still_yields_matches_and_cursor() {
        let p = parse("create request foo bar baz -H ");
        assert_eq!(p.errors[0].to_string(), "unexpected argument 'baz'");
        assert_eq!(p.matches.args.len(), 2);
        assert_eq!(p.cursor, Some(Expect::OptValue(OptKey::Header)));

        let p = parse("c var --bogus foo prod=");
        assert_eq!(p.errors[0].to_string(), "unknown option '--bogus'");
        assert_eq!(p.matches.args[0], arg(ArgKey::Name, "foo"));
        assert_eq!(p.cursor, Some(Expect::Arg(ArgKey::EnvVal)));
        assert_eq!(p.cursor_token.map(|t| t.raw), Some("prod="));
    }

    #[test]
    fn commands_from_matches() {
        use super::super::{CreateRequest, CreateVariable, DeleteRequests, SetEnvironment};
        let m = |line: &str| parse(line).matches;
        let err = |r: Result<CreateRequest, crate::error::Error>| r.map_err(|e| e.to_string());

        let req = CreateRequest::try_from(m("c req -H 'a: b' -m PUT foo url")).unwrap();
        assert_eq!((req.name.as_str(), req.url.as_str()), ("foo", "url"));
        assert_eq!(
            (req.method, req.headers),
            (Some("PUT".into()), vec!["a: b".into()])
        );
        assert_eq!(
            err(CreateRequest::try_from(m("c req foo"))),
            Err("missing argument <url>".into())
        );
        assert_eq!(
            err(CreateRequest::try_from(m("c req -H nope foo url"))),
            Err("invalid value 'nope', expected KEY: VALUE".into())
        );

        let var = CreateVariable::try_from(m("c var -s foo a=1 b=2")).unwrap();
        assert_eq!((var.env_vals.len(), var.is_secret), (2, true));
        assert!(CreateVariable::try_from(m("c var foo")).is_err());
        assert!(CreateVariable::try_from(m("c var foo a")).is_err());

        assert_eq!(DeleteRequests::from(m("rm r a b")).names, ["a", "b"]);
        assert_eq!(SetEnvironment::from(m("set env")).environment, None);
    }
}
