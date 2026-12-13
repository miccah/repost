//! Property tests for parser invariants.

use super::{parse_command, parse_completion};
use proptest::prelude::*;

/// A valid `create request` command line, built from aliases, options,
/// and quoted or bare words.
fn create_request_line() -> impl Strategy<Value = String> {
    let word = prop_oneof![
        "[a-z][a-z0-9-]{0,8}",
        "[a-z ]{1,8}".prop_map(|s| format!("'{s}'")),
    ];
    let opt = prop_oneof![
        word.clone().prop_map(|v| format!("-H {v}")),
        word.clone().prop_map(|v| format!("--header={v}")),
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
        let _ = parse_completion(&input);
    }

    #[test]
    fn valid_lines_parse(line in create_request_line()) {
        prop_assert!(parse_command(&line).is_ok(), "{line:?}");
    }

    #[test]
    fn every_prefix_has_a_completion(line in create_request_line()) {
        for (end, _) in line.char_indices().chain([(line.len(), ' ')]) {
            let prefix = &line[..end];
            let completion = parse_completion(prefix).ok().and_then(|(_, c)| c);
            prop_assert!(completion.is_some(), "{prefix:?}");
        }
    }
}
