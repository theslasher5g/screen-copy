//! Global hotkey syntax. Only a small, fixed grammar is accepted: one or more
//! modifiers (at least one of Ctrl, Alt, Super so that normal typing is never
//! hijacked) plus one key from A–Z, 0–9 or F1–F12.

const MODIFIERS: [&str; 4] = ["Ctrl", "Alt", "Shift", "Super"];

/// Returns the canonical spelling (`Ctrl+Alt+Shift+Super+<Key>`, modifiers in
/// that order) or `None` if the input is not allowed.
pub fn normalize(input: &str) -> Option<String> {
    if input.len() > 40 {
        return None;
    }
    let mut mods = [false; 4];
    let mut key: Option<String> = None;
    for part in input.split('+') {
        let part = part.trim();
        let lower = part.to_ascii_lowercase();
        let m = match lower.as_str() {
            "ctrl" | "control" => Some(0),
            "alt" => Some(1),
            "shift" => Some(2),
            "super" | "win" | "meta" | "cmd" => Some(3),
            _ => None,
        };
        if let Some(i) = m {
            if mods[i] {
                return None;
            }
            mods[i] = true;
        } else if key.is_none() && valid_key(&lower) {
            key = Some(lower.to_ascii_uppercase());
        } else {
            return None;
        }
    }
    let key = key?;
    if !(mods[0] || mods[1] || mods[3]) {
        return None;
    }
    let mut out: Vec<&str> = MODIFIERS
        .iter()
        .zip(mods)
        .filter_map(|(n, on)| on.then_some(*n))
        .collect();
    out.push(&key);
    Some(out.join("+"))
}

fn valid_key(k: &str) -> bool {
    let b = k.as_bytes();
    match b {
        [c] => c.is_ascii_lowercase() || c.is_ascii_digit(),
        [b'f', rest @ ..] => rest
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| {
                std::str::from_utf8(rest)
                    .ok()
                    .and_then(|r| r.parse::<u8>().ok())
            })
            .flatten()
            .is_some_and(|n| (1..=12).contains(&n)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_form() {
        assert_eq!(normalize("ctrl+alt+m").as_deref(), Some("Ctrl+Alt+M"));
        assert_eq!(
            normalize("Shift + Ctrl + F5").as_deref(),
            Some("Ctrl+Shift+F5")
        );
        assert_eq!(normalize("Super+1").as_deref(), Some("Super+1"));
        assert_eq!(normalize("Ctrl+Alt+M"), normalize("alt+CTRL+m"));
    }

    #[test]
    fn rejects_unsafe_or_odd_input() {
        for bad in [
            "",
            "M",
            "Shift+M",
            "Ctrl+",
            "Ctrl+Alt",
            "Ctrl+M+N",
            "Ctrl+Ctrl+M",
            "Ctrl+F13",
            "Ctrl+F0",
            "Ctrl+Tab",
            "Ctrl+ä",
            "Ctrl+Alt+M; rm",
            &"Ctrl+".repeat(20),
        ] {
            assert_eq!(normalize(bad), None, "{bad}");
        }
    }
}
