//! Split a command line into shell-like words. Knows nothing about
//! commands, so adding a command never touches it.

use std::borrow::Cow;
use std::ops::Range;

/// One word of the input line.
#[derive(Debug, PartialEq, Clone)]
pub(super) struct Token<'a> {
    /// The word exactly as typed.
    pub(super) raw: &'a str,
    /// The word's value.
    pub(super) value: Cow<'a, str>,
    /// Byte range of `raw` in the input line.
    pub(super) span: Range<usize>,
}

/// Split `input` into words separated by whitespace.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by the walker in section 4")
)]
pub(super) fn lex(input: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut pos = 0;
    while let Some(start) = input[pos..].find(|c: char| !c.is_whitespace()) {
        let start = pos + start;
        let end = input[start..]
            .find(char::is_whitespace)
            .map_or(input.len(), |len| start + len);
        let raw = &input[start..end];
        tokens.push(Token {
            raw,
            value: Cow::Borrowed(raw),
            span: start..end,
        });
        pos = end;
    }
    tokens
}

#[cfg(test)]
mod test {
    use super::*;

    fn values(input: &str) -> Vec<String> {
        lex(input)
            .into_iter()
            .map(|t| t.value.into_owned())
            .collect()
    }

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(
            values("  create\trequest  foo "),
            ["create", "request", "foo"]
        );
        let tokens = lex(" ab cd");
        assert_eq!(tokens[1].raw, "cd");
        assert_eq!(tokens[1].span, 4..6);
    }
}
