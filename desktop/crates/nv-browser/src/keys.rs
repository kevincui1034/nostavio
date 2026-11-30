//! `KeyboardEvent.key` values to what `Input.dispatchKeyEvent` needs.

/// `code`, Windows virtual key code, and the text a key types (if any) without modifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyInfo {
    pub key: String,
    pub code: String,
    pub vk: i64,
    pub text: Option<String>,
}

/// CDP modifier bits: Alt=1, Ctrl=2, Meta=4, Shift=8.
pub(crate) fn modifiers(shift: bool, ctrl: bool, alt: bool, meta: bool) -> i64 {
    (alt as i64) | ((ctrl as i64) << 1) | ((meta as i64) << 2) | ((shift as i64) << 3)
}

pub(crate) fn key_info(key: &str) -> KeyInfo {
    let named = |code: &str, vk: i64, text: Option<&str>| KeyInfo {
        key: key.to_string(),
        code: code.to_string(),
        vk,
        text: text.map(str::to_string),
    };
    match key {
        "Enter" => named("Enter", 13, Some("\r")),
        "Tab" => named("Tab", 9, None),
        "Backspace" => named("Backspace", 8, None),
        "Escape" | "Esc" => named("Escape", 27, None),
        "Delete" => named("Delete", 46, None),
        "Insert" => named("Insert", 45, None),
        "Home" => named("Home", 36, None),
        "End" => named("End", 35, None),
        "PageUp" => named("PageUp", 33, None),
        "PageDown" => named("PageDown", 34, None),
        "ArrowLeft" => named("ArrowLeft", 37, None),
        "ArrowUp" => named("ArrowUp", 38, None),
        "ArrowRight" => named("ArrowRight", 39, None),
        "ArrowDown" => named("ArrowDown", 40, None),
        "Shift" => named("ShiftLeft", 16, None),
        "Control" => named("ControlLeft", 17, None),
        "Alt" => named("AltLeft", 18, None),
        "Meta" => named("MetaLeft", 91, None),
        "CapsLock" => named("CapsLock", 20, None),
        " " | "Space" | "Spacebar" => KeyInfo {
            key: " ".into(),
            code: "Space".into(),
            vk: 32,
            text: Some(" ".into()),
        },
        k if k.len() >= 2
            && k.starts_with('F')
            && k[1..].parse::<i64>().is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            let n = k[1..].parse::<i64>().unwrap_or(1);
            named(k, 111 + n, None)
        }
        k => {
            let mut chars = k.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => char_info(c),
                _ => named("", 0, None),
            }
        }
    }
}

fn char_info(c: char) -> KeyInfo {
    let (code, vk): (String, i64) = if c.is_ascii_alphabetic() {
        let up = c.to_ascii_uppercase();
        (format!("Key{up}"), up as i64)
    } else if c.is_ascii_digit() {
        (format!("Digit{c}"), c as i64)
    } else {
        let (code, vk) = match c {
            ')' => ("Digit0", 48),
            '!' => ("Digit1", 49),
            '@' => ("Digit2", 50),
            '#' => ("Digit3", 51),
            '$' => ("Digit4", 52),
            '%' => ("Digit5", 53),
            '^' => ("Digit6", 54),
            '&' => ("Digit7", 55),
            '*' => ("Digit8", 56),
            '(' => ("Digit9", 57),
            ';' | ':' => ("Semicolon", 186),
            '=' | '+' => ("Equal", 187),
            ',' | '<' => ("Comma", 188),
            '-' | '_' => ("Minus", 189),
            '.' | '>' => ("Period", 190),
            '/' | '?' => ("Slash", 191),
            '`' | '~' => ("Backquote", 192),
            '[' | '{' => ("BracketLeft", 219),
            '\\' | '|' => ("Backslash", 220),
            ']' | '}' => ("BracketRight", 221),
            '\'' | '"' => ("Quote", 222),
            _ => ("", 0),
        };
        (code.to_string(), vk)
    };
    KeyInfo {
        key: c.to_string(),
        code,
        vk,
        text: Some(c.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_keys() {
        let e = key_info("Enter");
        assert_eq!(
            (e.code.as_str(), e.vk, e.text.as_deref()),
            ("Enter", 13, Some("\r"))
        );
        let a = key_info("a");
        assert_eq!(
            (a.code.as_str(), a.vk, a.text.as_deref()),
            ("KeyA", 65, Some("a"))
        );
        let q = key_info("?");
        assert_eq!((q.code.as_str(), q.vk), ("Slash", 191));
        assert_eq!(key_info("F5").vk, 116);
        assert_eq!(key_info("ArrowDown").vk, 40);
        assert_eq!(key_info("é").text.as_deref(), Some("é"));
        assert_eq!(modifiers(true, true, false, false), 10);
        assert_eq!(modifiers(false, false, true, true), 5);
    }
}
