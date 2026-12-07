//! Redaction helpers: serials, IPs and ports must never appear in clear text in
//! logs or error messages.

/// Masks a serial, keeping only the last 4 characters of a USB serial for
/// recognisability. Network serials (containing ':' or mDNS names) are fully
/// masked except for the kind.
pub fn mask_serial(serial: &str) -> String {
    if serial.contains("._adb-tls-connect.") || serial.contains("._adb.") {
        return "•••(mdns)".to_owned();
    }
    if serial.contains(':') {
        return "•••(ip)".to_owned();
    }
    let chars: Vec<char> = serial.chars().collect();
    if chars.len() <= 4 {
        return "••••".to_owned();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("•••{tail}")
}

/// Removes anything that looks like an IPv4/IPv6 address (optionally with a
/// port or a scheme prefix such as `tcp:`), an mDNS service name or a 6-digit
/// pairing code from free text (e.g. adb stderr) before it is shown in the UI
/// or written to a log.
pub fn scrub_text(text: &str) -> String {
    let is_token_char =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '%' | '_' | '-' | '[' | ']');
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if !token.is_empty() {
            if looks_sensitive(token) {
                out.push_str("[redacted]");
            } else {
                out.push_str(token);
            }
            token.clear();
        }
    };
    for c in text.chars() {
        if is_token_char(c) {
            token.push(c);
        } else {
            flush(&mut token, &mut out);
            out.push(c);
        }
    }
    flush(&mut token, &mut out);
    out
}

fn looks_sensitive(token: &str) -> bool {
    let t = token.trim_matches(|c: char| matches!(c, '[' | ']' | '.' | ':' | '-'));
    if t.is_empty() {
        return false;
    }
    // Pairing code: exactly 6 digits.
    let code = t.len() == 6 && t.bytes().all(|b| b.is_ascii_digit());
    // mDNS service names carry the device serial.
    let mdns = t.contains("._adb-tls-") || t.contains("._adb.");
    // IPv6: optional `scheme:` prefix, then hex digits with at least two colons.
    let v6_part = match t.split_once(':') {
        Some((scheme, rest))
            if !scheme.is_empty()
                && scheme.bytes().all(|b| b.is_ascii_lowercase())
                && scheme.len() <= 5
                && !scheme.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            rest
        }
        _ => t,
    };
    // Drop an interface zone id (`%wlan0`), which may contain any letters.
    let v6_owned: String = match v6_part.find('%') {
        Some(p) => {
            let end = v6_part[p..].find(']').map_or(v6_part.len(), |e| p + e);
            format!("{}{}", &v6_part[..p], &v6_part[end..])
        }
        None => v6_part.to_owned(),
    };
    let v6_part = v6_owned.trim_matches(|c: char| matches!(c, '[' | ']'));
    let ipv6 = v6_part.matches(':').count() >= 2
        && v6_part
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.' | '%' | '[' | ']'));
    code || mdns || ipv6 || contains_ipv4(t)
}

/// Finds a dotted quad (`a.b.c.d`, each 1-3 digits) anywhere in the token.
fn contains_ipv4(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_digit()) {
            let mut j = i;
            let mut groups = 0;
            loop {
                let start = j;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                let len = j - start;
                if len == 0 || len > 3 {
                    break;
                }
                groups += 1;
                if groups == 4 {
                    return true;
                }
                if j < b.len() && b[j] == b'.' {
                    j += 1;
                } else {
                    break;
                }
            }
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_usb_serial() {
        assert_eq!(mask_serial("A1B2C3D4E5"), "•••D4E5");
        assert_eq!(mask_serial("abc"), "••••");
    }

    #[test]
    fn masks_network_serials_completely() {
        assert_eq!(mask_serial("192.168.1.20:37123"), "•••(ip)");
        assert_eq!(
            mask_serial("adb-XYZ-abc._adb-tls-connect._tcp"),
            "•••(mdns)"
        );
    }

    #[test]
    fn scrubs_addresses_and_codes() {
        let s = scrub_text("failed to connect to '192.168.1.20:37123': Connection refused");
        assert!(!s.contains("192.168"), "{s}");
        assert!(s.contains("Connection refused"));

        let s = scrub_text("Failed: Wrong password or connection was dropped. code 123456");
        assert!(!s.contains("123456"), "{s}");

        let s = scrub_text("cannot connect to fe80::1c2d:3e4f:37000 now");
        assert!(!s.contains("fe80"), "{s}");

        let s = scrub_text("device adb-ABC-xy._adb-tls-connect._tcp not found");
        assert!(!s.contains("adb-ABC"), "{s}");

        let s = scrub_text("cannot connect to daemon at tcp:10.1.2.3:5037");
        assert!(!s.contains("10.1.2.3"), "{s}");

        let s = scrub_text("failed to connect to [fe80::1%wlan0]:40000");
        assert!(!s.contains("fe80"), "{s}");
    }

    #[test]
    fn keeps_harmless_text() {
        let t = "adb: device unauthorized. This adb server's $ADB_VENDOR_KEYS is not set";
        assert_eq!(scrub_text(t), t);
        assert_eq!(
            scrub_text("Version 37.0.1-15733141"),
            "Version 37.0.1-15733141"
        );
        let v = "Android Debug Bridge version 1.0.41";
        assert_eq!(scrub_text(v), v);
    }
}
