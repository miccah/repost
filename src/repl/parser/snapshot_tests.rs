//! Snapshot tests for what the parser reports back: error messages for
//! execution and partial results for completion. Review changes with
//! `cargo insta review`.
//!
//! The same inputs run through the old nom parser and the walker, so the
//! two can be compared until the old one is gone.

use super::walk;
use super::{old_parse_completion, parse_command};
use std::fmt::Write;

/// Lines to execute.
const EXECUTE: &[&str] = &[
    "",
    "foo",
    "create",
    "create foo",
    "create request",
    "create request foo",
    "create request foo bar baz",
    "create request foo bar --bogus",
    "create request foo bar --foo-bar",
    "create request foo bar -H",
    "create request foo bar -H --x",
    "create request foo 'bar",
    "create variable foo",
    "delete requests --nope",
];

/// Lines to complete at the end of.
const COMPLETE: &[&str] = &[
    "",
    "c",
    "create",
    "create ",
    "create re",
    "create request ",
    "create request foo",
    "create request foo ",
    "create request foo -",
    "create request foo -H ",
    "create request foo -H 'Cont",
    "create request foo --method ",
    "create request foo bar ",
    "create request foo bar baz ",
    "create variable foo ",
    "create variable foo prod=",
    "print requests ",
    "set environment ",
    "help ",
];

/// Run `f` over every input and render one `input => output` block each.
fn table(inputs: &[&str], f: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    for input in inputs {
        writeln!(out, "{input:?}\n  => {}\n", f(input)).expect("write to String");
    }
    out
}

fn snapshot(name: &str, rendered: String) {
    insta::with_settings!({ omit_expression => true }, {
        insta::assert_snapshot!(name, rendered);
    });
}

#[test]
fn parse_errors() {
    let rendered = table(EXECUTE, |i| match parse_command(i) {
        Ok(cmd) => format!("Ok({cmd:?})"),
        Err(err) => format!("Err({err})"),
    });
    snapshot("parse_errors", rendered);
}

#[test]
fn completions() {
    let rendered = table(COMPLETE, |i| match old_parse_completion(i) {
        Ok((builder, completion)) => format!("{completion:?}\n     {builder:?}"),
        Err(err) => format!("Err({err})"),
    });
    snapshot("completions", rendered);
}

#[test]
fn walk_errors() {
    let rendered = table(EXECUTE, |i| {
        let p = walk::parse(i);
        match p.errors.first() {
            Some(err) => format!("Err({err})"),
            None => format!("Ok({:?} {:?})", p.kind, p.matches),
        }
    });
    snapshot("walk_errors", rendered);
}

#[test]
fn walk_completions() {
    let rendered = table(COMPLETE, |i| {
        let p = walk::parse(i);
        let word = p.cursor_token.map(|t| t.raw);
        format!("{:?} at {word:?}\n     {:?}", p.cursor, p.matches)
    });
    snapshot("walk_completions", rendered);
}

#[test]
fn help() {
    let mut rendered = super::help(None);
    for spec in super::COMMANDS {
        rendered += &format!("\n{}\n{}", "-".repeat(76), super::help(Some(&spec.kind)));
    }
    snapshot("help", rendered);
}
