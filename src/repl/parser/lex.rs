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
    /// Whether whitespace ended the word. `false` for the word the cursor
    /// is on: the last word with no trailing space, which includes any word
    /// with an unterminated quote.
    pub(super) closed: bool,
    /// Whether the word opens a quote it never closes.
    pub(super) unterminated: bool,
}

/// Split `input` into words separated by whitespace, shell style:
///
/// - `'..'` and `".."` quote whitespace. Inside them a backslash only
///   escapes that quote or another backslash.
/// - Outside quotes a backslash escapes any character.
/// - Quoted and plain parts glue together: `a'b c'` is the word `ab c`.
/// - An unterminated quote runs to the end of the line.
pub(super) fn lex(input: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    loop {
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let Some(&(start, _)) = chars.peek() else {
            break;
        };
        let mut value = String::new();
        let mut plain = true;
        let mut quote = None;
        let mut end = input.len();
        while let Some((i, c)) = chars.next() {
            match (quote, c) {
                (None, c) if c.is_whitespace() => {
                    end = i;
                    break;
                }
                (None, '\'' | '"') => quote = Some(c),
                (Some(q), c) if c == q => quote = None,
                (None, '\\') => {
                    if let Some((_, next)) = chars.next() {
                        value.push(next);
                    }
                }
                (Some(q), '\\') => match chars.next_if(|&(_, n)| n == q || n == '\\') {
                    Some((_, next)) => value.push(next),
                    None => value.push('\\'),
                },
                (_, c) => {
                    value.push(c);
                    continue;
                }
            }
            plain = false;
        }
        let raw = &input[start..end];
        tokens.push(Token {
            raw,
            value: if plain {
                Cow::Borrowed(raw)
            } else {
                Cow::Owned(value)
            },
            span: start..end,
            closed: end < input.len(),
            unterminated: quote.is_some(),
        });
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

    #[test]
    fn quotes_and_escapes() {
        assert_eq!(values(r#"-H 'a b' "c d""#), ["-H", "a b", "c d"]);
        assert_eq!(values(r"a\ b c"), ["a b", "c"]);
        assert_eq!(values(r#"'it\'s' "say \"hi\"""#), ["it's", r#"say "hi""#]);
        assert_eq!(values(r"'a\b'"), [r"a\b"]);
        assert_eq!(values("a'b c'd"), ["ab cd"]);
        assert_eq!(values("''"), [""]);
        let tokens = lex("x 'a b");
        assert_eq!(tokens[1].raw, "'a b");
        assert_eq!(tokens[1].value, "a b");
        assert!(tokens[1].unterminated);
        assert!(!lex("'a b'")[0].unterminated);
    }

    #[test]
    fn empty_and_blank() {
        assert!(lex("").is_empty());
        assert!(lex(" \t ").is_empty());
    }

    #[test]
    fn closed() {
        let closed = |input| lex(input).iter().map(|t| t.closed).collect::<Vec<_>>();
        assert_eq!(closed("a b"), [true, false]);
        assert_eq!(closed("a b "), [true, true]);
        assert_eq!(closed("a 'b "), [true, false]);
        assert_eq!(closed(r"a b\"), [true, false]);
    }
}
