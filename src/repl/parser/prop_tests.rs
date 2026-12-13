//! Property tests for parser invariants.

use super::{old_parse_completion, parse_command};
use proptest::prelude::*;

/// A valid `create request` command line, built from aliases, options,
/// and quoted or bare words.
fn create_request_line() -> impl Strategy<Value = String> {
    let word = prop_oneof![
        "[a-z][a-z0-9-]{0,8}",
        "[a-z ]{1,8}".prop_map(|s| format!("'{s}'")),
    ];
    // Headers have to look like KEY: VALUE.
    let header = ("[A-Za-z-]{1,8}", "[a-z0-9 ]{0,8}").prop_map(|(k, v)| format!("'{k}: {v}'"));
    let opt = prop_oneof![
        header.clone().prop_map(|v| format!("-H {v}")),
        header.prop_map(|v| format!("--header={v}")),
        Just("--method POST".to_string()),
    ];
    (
        prop::sample::select(&["create", "new", "add", "c"][..]),
        prop::sample::select(&["request", "req", "r"][..]),
        prop::collection::vec(opt, 0..3),
        word.clone(),
        word,
    )
        .prop_map(|(cmd, sub, opts, name, url)| {
            let mut parts = vec![cmd.to_string(), sub.to_string()];
            parts.extend(opts);
            parts.push(name);
            parts.push(url);
            parts.join(" ")
        })
}

proptest! {
    #[test]
    fn parse_never_panics(input in "\\PC{0,40}") {
        let _ = parse_command(&input);
        let _ = old_parse_completion(&input);
    }

    #[test]
    fn valid_lines_parse(line in create_request_line()) {
        prop_assert!(parse_command(&line).is_ok(), "{line:?}");
    }

    #[test]
    fn every_prefix_has_a_completion(line in create_request_line()) {
        for (end, _) in line.char_indices().chain([(line.len(), ' ')]) {
            let prefix = &line[..end];
            let completion = old_parse_completion(prefix).ok().and_then(|(_, c)| c);
            prop_assert!(completion.is_some(), "{prefix:?}");
        }
    }
}

proptest! {
    #[test]
    fn lex_spans_match_input(input in r#"[a-z '"\\ \t]{0,30}"#) {
        let tokens = super::lex::lex(&input);
        let mut prev_end = 0;
        for (i, t) in tokens.iter().enumerate() {
            prop_assert_eq!(t.raw, &input[t.span.clone()]);
            prop_assert!(t.span.start >= prev_end, "spans overlap: {:?}", tokens);
            prop_assert!(!t.raw.is_empty());
            prop_assert!(t.closed || i == tokens.len() - 1, "only the last word can be open");
            prev_end = t.span.end;
        }
    }

    #[test]
    fn lex_plain_words_are_unchanged(words in prop::collection::vec("[a-z0-9-]{1,8}", 0..6)) {
        let line = words.join(" ");
        let values: Vec<_> = super::lex::lex(&line).into_iter().map(|t| t.value).collect();
        prop_assert_eq!(values, words);
    }
}

proptest! {
    #[test]
    fn walk_never_panics(input in "\\PC{0,40}") {
        let _ = super::walk::parse(&input);
    }

    #[test]
    fn walk_valid_lines_have_no_errors(line in create_request_line()) {
        let p = super::walk::parse(&line);
        prop_assert_eq!(p.errors, vec![], "{:?}", line);
        prop_assert_eq!(p.matches.args.len(), 2, "{:?}", line);
    }

    #[test]
    fn walk_every_prefix_has_a_cursor(line in create_request_line()) {
        for (end, _) in line.char_indices().chain([(line.len(), ' ')]) {
            let prefix = &line[..end];
            prop_assert!(super::walk::parse(prefix).cursor.is_some(), "{:?}", prefix);
        }
    }

    #[test]
    fn walk_error_spans_are_in_the_line(input in "[a-z '\"=-]{0,30}") {
        let line = format!("create request {input}");
        for err in super::walk::parse(&line).errors {
            if let Some(span) = err.span {
                prop_assert!(line.get(span.clone()).is_some(), "{:?} {:?}", line, span);
            }
        }
    }
}
