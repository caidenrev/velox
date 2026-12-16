#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonTokenKind {
    Key,
    String,
    Number,
    Bool,
    Null,
    Punctuation,
    Whitespace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonSpan {
    pub kind: JsonTokenKind,
    pub text: String,
}

/// Validates and pretty-prints JSON, returning `(line, column, message)` on syntax error.
pub fn format_json_with_line_error(raw: &str) -> Result<String, (usize, usize, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(val) => serde_json::to_string_pretty(&val).map_err(|e| (1, 1, e.to_string())),
        Err(e) => Err((e.line(), e.column(), e.to_string())),
    }
}

/// Lightweight pure-Rust JSON tokenizer for syntax-highlighted Monochrome Bento code display.
pub fn tokenize_json_for_highlight(pretty: &str) -> Vec<JsonSpan> {
    let bytes = pretty.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push(JsonSpan {
                kind: JsonTokenKind::Whitespace,
                text: pretty[start..i].to_string(),
            });
            continue;
        }

        if b == b'"' {
            let start = i;
            i += 1;
            let mut escaped = false;
            while i < bytes.len() {
                let c = bytes[i];
                i += 1;
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'"' {
                    break;
                }
            }
            // Look ahead past whitespace to determine whether this string is an object key (`:`)
            let mut look = i;
            while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let kind = if look < bytes.len() && bytes[look] == b':' {
                JsonTokenKind::Key
            } else {
                JsonTokenKind::String
            };
            out.push(JsonSpan {
                kind,
                text: pretty[start..i].to_string(),
            });
            continue;
        }

        if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            out.push(JsonSpan {
                kind: JsonTokenKind::Punctuation,
                text: pretty[i..i + 1].to_string(),
            });
            i += 1;
            continue;
        }

        if b == b'-' || b.is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'-' | b'+' | b'e' | b'E'))
            {
                i += 1;
            }
            out.push(JsonSpan {
                kind: JsonTokenKind::Number,
                text: pretty[start..i].to_string(),
            });
            continue;
        }

        if pretty[i..].starts_with("true") {
            out.push(JsonSpan {
                kind: JsonTokenKind::Bool,
                text: "true".into(),
            });
            i += 4;
            continue;
        }
        if pretty[i..].starts_with("false") {
            out.push(JsonSpan {
                kind: JsonTokenKind::Bool,
                text: "false".into(),
            });
            i += 5;
            continue;
        }
        if pretty[i..].starts_with("null") {
            out.push(JsonSpan {
                kind: JsonTokenKind::Null,
                text: "null".into(),
            });
            i += 4;
            continue;
        }

        // Fallback for non-JSON text
        let ch = pretty[i..].chars().next().unwrap();
        let len = ch.len_utf8();
        out.push(JsonSpan {
            kind: JsonTokenKind::Punctuation,
            text: pretty[i..i + len].to_string(),
        });
        i += len;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_exact_line_and_column_for_broken_json_body() {
        let broken = "{\n  \"nama\": \"Budi\",\n  \"umur\": \n}";
        let err = format_json_with_line_error(broken).unwrap_err();
        assert_eq!(err.0, 4);
    }

    #[test]
    fn tokenizes_json_keys_strings_numbers_and_booleans() {
        let pretty = format_json_with_line_error(r#"{"ok":true,"count":42,"msg":"halo","x":null}"#)
            .unwrap();
        let spans = tokenize_json_for_highlight(&pretty);
        assert!(spans
            .iter()
            .any(|s| s.kind == JsonTokenKind::Key && s.text == "\"ok\""));
        assert!(spans
            .iter()
            .any(|s| s.kind == JsonTokenKind::Bool && s.text == "true"));
        assert!(spans
            .iter()
            .any(|s| s.kind == JsonTokenKind::Number && s.text == "42"));
        assert!(spans
            .iter()
            .any(|s| s.kind == JsonTokenKind::String && s.text == "\"halo\""));
        assert!(spans
            .iter()
            .any(|s| s.kind == JsonTokenKind::Null && s.text == "null"));
    }
}
