//! The small text KeyValues subset used by Steam's local ACF/VDF files.
#[derive(Debug)]
pub enum Value {
    Text(String),
    Object(Object),
}

pub type Object = Vec<(String, Value)>;

pub fn field<'a>(object: &'a Object, key: &str) -> Option<&'a Value> {
    object
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value)
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn object(&self) -> Option<&Object> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }
}

#[derive(Debug)]
enum Token {
    Text(String),
    Open,
    Close,
}

pub fn parse(input: &str) -> Result<Object, &'static str> {
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    let mut tokens = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '"' => {
                let mut text = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => match chars.next().ok_or("unfinished escape")? {
                            '\\' => text.push('\\'),
                            '"' => text.push('"'),
                            'n' => text.push('\n'),
                            'r' => text.push('\r'),
                            't' => text.push('\t'),
                            other => {
                                text.push('\\');
                                text.push(other);
                            }
                        },
                        other => text.push(other),
                    }
                }
                if !closed {
                    return Err("unfinished string");
                }
                tokens.push(Token::Text(text));
            }
            other => {
                let mut text = String::from(other);
                while chars
                    .peek()
                    .is_some_and(|c| !c.is_whitespace() && *c != '{' && *c != '}')
                {
                    text.push(chars.next().unwrap());
                }
                tokens.push(Token::Text(text));
            }
        }
    }
    object(&mut tokens.into_iter().peekable(), 0)
}

fn object(
    tokens: &mut std::iter::Peekable<std::vec::IntoIter<Token>>,
    depth: usize,
) -> Result<Object, &'static str> {
    if depth > 32 {
        return Err("too deeply nested");
    }
    let mut result = Vec::new();
    loop {
        let key = match tokens.next() {
            Some(Token::Text(key)) => key,
            Some(Token::Close) if depth > 0 => return Ok(result),
            None if depth == 0 => return Ok(result),
            _ => return Err("invalid object"),
        };
        let value = match tokens.next() {
            Some(Token::Text(text)) => Value::Text(text),
            Some(Token::Open) => Value::Object(object(tokens, depth + 1)?),
            _ => return Err("missing value"),
        };
        result.push((key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_escapes_unicode_and_bare_keys() {
        let parsed =
            parse("\u{feff}// header\nLibraryFolders { 0 { path \"/mnt/Игры \\\"Steam\\\"\" } }")
                .unwrap();
        let libraries = field(&parsed, "libraryfolders").unwrap().object().unwrap();
        let library = field(libraries, "0").unwrap().object().unwrap();
        assert_eq!(
            field(library, "path").unwrap().text(),
            Some("/mnt/Игры \"Steam\"")
        );
    }

    #[test]
    fn rejects_truncated_and_unbalanced_files() {
        for source in [
            "\"unterminated",
            "AppState { name",
            "AppState { name value",
            "key value }",
        ] {
            assert!(parse(source).is_err(), "accepted {source}");
        }
    }
}
