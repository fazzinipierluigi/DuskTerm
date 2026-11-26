//! POSIX shell quoting for command lines a module sends to a remote shell, such as an SSH exec
//! channel's command, which the server hands to the user's login shell as `$SHELL -c <line>`.

use std::borrow::Cow;

/// `text` between single quotes, each `'` in it written `'\''`. The shell reads it back as the
/// exact bytes, whatever they are.
#[must_use]
pub fn quote_always(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if c == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

/// `text` as one shell word: as is when it holds only characters no shell treats specially
/// (letters, digits and `_-./:@%+,=`), else [`quote_always`]. An empty `text` is `''`.
#[must_use]
pub fn quote(text: &str) -> Cow<'_, str> {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:@%+,=".contains(c));
    if plain {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(quote_always(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_quoted_only_when_needed() {
        assert_eq!(quote("attach"), "attach");
        assert_eq!(quote("-t"), "-t");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
        assert_eq!(quote("#{x}"), "'#{x}'");
        assert_eq!(quote("é"), "'é'");
        assert_eq!(quote_always("ok"), "'ok'");
    }
}
