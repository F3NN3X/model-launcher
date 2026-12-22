//! A report for telling someone about a problem, without what is private.

use std::path::Path;

/// Words after which an option's value is a secret.
const SECRET_OPTIONS: [&str; 4] = ["key", "token", "password", "secret"];

/// `text` without the user's folder and name, keys and tokens.
pub fn redact(text: &str, home: &Path) -> String {
    let home = home.to_string_lossy();
    let mut text = replace_any_case(text, &home, "~");
    text = replace_any_case(&text, &home.replace('\\', "/"), "~");
    // The name alone also shows in other paths. Very short ones are in words.
    let name = home.rsplit(['\\', '/']).next().unwrap_or_default();
    if name.len() >= 4 {
        text = replace_any_case(&text, name, "<user>");
    }
    text.lines().map(redact_line).collect::<Vec<_>>().join("\n")
}

/// Windows' paths do not tell upper from lower case.
fn replace_any_case(text: &str, what: &str, with: &str) -> String {
    if what.is_empty() {
        return text.into();
    }
    // Only ASCII changes, so places in both texts are the same.
    let (lower, what) = (text.to_ascii_lowercase(), what.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in lower.match_indices(&what) {
        out.push_str(&text[from..at]);
        out.push_str(with);
        from = at + what.len();
    }
    out.push_str(&text[from..]);
    out
}

fn redact_line(line: &str) -> String {
    let mut hide_next = false;
    let words = line.split(' ').map(|word| {
        let hide = std::mem::take(&mut hide_next) && !word.is_empty();
        let bare = word.trim_start_matches(['"', '\'', '(', '=']);
        if hide
            || ["hf_", "ml-", "sk-"]
                .iter()
                .any(|start| is_secret(bare, start))
        {
            return "<hidden>".to_string();
        }
        let option = word.trim_start_matches(['"', '\'']);
        if let Some(name) = option.strip_prefix("--") {
            let (name, value) = name.split_once('=').unwrap_or((name, ""));
            if name.split('-').any(|part| SECRET_OPTIONS.contains(&part)) {
                if value.is_empty() {
                    hide_next = true;
                } else {
                    return format!("--{name}=<hidden>");
                }
            }
        }
        if word.eq_ignore_ascii_case("bearer") {
            hide_next = true;
        }
        word.to_string()
    });
    words.collect::<Vec<_>>().join(" ")
}

fn is_secret(word: &str, start: &str) -> bool {
    word.strip_prefix(start)
        .is_some_and(|rest| rest.chars().take_while(char::is_ascii_alphanumeric).count() >= 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_private_is_left() {
        let home = Path::new(r"C:\Users\Someone");
        let text = "open C:\\users\\someone\\x and C:/Users/Someone/y\nfor Someone\n--api-key abc --port 1 --hf-token=xyz --max-tokens 5\nAuthorization: Bearer qwerty\n\"hf_0123456789abcdefXYZ\" ml-short";
        let clean = redact(text, home);
        assert_eq!(
            clean,
            "open ~\\x and ~/y\nfor <user>\n--api-key <hidden> --port 1 --hf-token=<hidden> --max-tokens 5\nAuthorization: Bearer <hidden>\n<hidden> ml-short"
        );
    }
}
