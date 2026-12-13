//! Snapshot tests for what the parser reports back: error messages for
//! execution and partial results for completion. Review changes with
//! `cargo insta review`.

use super::{parse_command, parse_completion};
use std::fmt::Write;

/// Run `f` over every input and render one `input => output` block each.
fn table(inputs: &[&str], f: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    for input in inputs {
        writeln!(out, "{input:?}\n  => {}\n", f(input)).expect("write to String");
    }
    out
}

#[test]
fn parse_errors() {
    let inputs = [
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
    let rendered = table(&inputs, |i| match parse_command(i) {
        Ok(cmd) => format!("Ok({cmd:?})"),
        Err(err) => format!("Err({err})"),
    });
    insta::with_settings!({ omit_expression => true }, {
        insta::assert_snapshot!(rendered);
    });
}

#[test]
fn completions() {
    let inputs = [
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
    let rendered = table(&inputs, |i| match parse_completion(i) {
        Ok((builder, completion)) => format!("{completion:?}\n     {builder:?}"),
        Err(err) => format!("Err({err})"),
    });
    insta::with_settings!({ omit_expression => true }, {
        insta::assert_snapshot!(rendered);
    });
}
