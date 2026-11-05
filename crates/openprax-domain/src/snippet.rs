//! Textbausteine: `#kürzel` expands to stored text (P2-11, spec 7.2).

/// Normalizes a shortcut: lowercase, without a leading `#`. Valid shortcuts
/// are 1–20 letters, digits, `-` or `_`.
pub fn normalize_shortcut(s: &str) -> Result<String, String> {
    let s = s.trim().trim_start_matches('#').to_lowercase();
    if s.is_empty()
        || s.chars().count() > 20
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Kürzel: 1–20 Buchstaben, Ziffern, - oder _ (ohne Leerzeichen).".into());
    }
    Ok(s)
}

fn is_shortcut_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// Replaces every complete `#kürzel` in `text` for which `lookup` returns a
/// text. Unknown shortcuts stay as typed.
pub fn expand_all(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('#') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let end = after
            .find(|c: char| !is_shortcut_char(c))
            .unwrap_or(after.len());
        let word = &after[..end];
        let preceded_ok = out.chars().last().is_none_or(|c| !is_shortcut_char(c));
        let expansion = (preceded_ok && !word.is_empty())
            .then(|| lookup(&word.to_lowercase()))
            .flatten();
        if let Some(expansion) = expansion {
            out.push_str(&expansion);
        } else {
            out.push('#');
            out.push_str(word);
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Live expansion while typing: if `text` ends with `#kürzel` followed by one
/// space or punctuation character, returns the text with that shortcut
/// expanded. Otherwise `None`.
pub fn expand_last(text: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    let trigger = text.chars().last()?;
    if is_shortcut_char(trigger) || trigger == '#' {
        return None;
    }
    let body = &text[..text.len() - trigger.len_utf8()];
    let hash = body.rfind('#')?;
    let word = &body[hash + 1..];
    if word.is_empty() || !word.chars().all(is_shortcut_char) {
        return None;
    }
    if body[..hash].chars().last().is_some_and(is_shortcut_char) {
        return None; // part of a word like "Nr#3"
    }
    let expansion = lookup(&word.to_lowercase())?;
    Some(format!("{}{expansion}{trigger}", &body[..hash]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(k: &str) -> Option<String> {
        match k {
            "aku" => Some("Akupunktur, 20 Minuten Liegezeit".into()),
            "rr" => Some("Blutdruck".into()),
            _ => None,
        }
    }

    #[test]
    fn shortcut_rules() {
        assert_eq!(normalize_shortcut(" #AKU ").unwrap(), "aku");
        assert_eq!(normalize_shortcut("fuß-bad").unwrap(), "fuß-bad");
        assert!(normalize_shortcut("zwei worte").is_err());
        assert!(normalize_shortcut("#").is_err());
    }

    #[test]
    fn expand_while_typing() {
        assert_eq!(
            expand_last("T: #aku ", lookup).as_deref(),
            Some("T: Akupunktur, 20 Minuten Liegezeit ")
        );
        assert_eq!(expand_last("#RR.", lookup).as_deref(), Some("Blutdruck."));
        assert_eq!(expand_last("#aku", lookup), None, "no trigger yet");
        assert_eq!(expand_last("#xyz ", lookup), None, "unknown");
        assert_eq!(expand_last("Nr#aku ", lookup), None, "inside a word");
    }

    #[test]
    fn expand_everything_on_save() {
        assert_eq!(
            expand_all("#aku und #rr, #xyz", lookup),
            "Akupunktur, 20 Minuten Liegezeit und Blutdruck, #xyz"
        );
        assert_eq!(expand_all("Raum#rr", lookup), "Raum#rr");
        assert_eq!(expand_all("kein Kürzel", lookup), "kein Kürzel");
    }
}
