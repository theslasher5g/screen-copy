//! Persistent settings: schema, built-in profiles, validation and migration.
//!
//! The settings file contains no secrets (no IPs, no serials, no pairing
//! data); those live in the OS keystore. Every field is validated on load:
//! an invalid field falls back to its default instead of discarding the
//! whole file, and the field name (never its value) is reported.

use crate::domain::hotkey;
use crate::domain::scrcpy_args::{InputMode, MirrorOptions};
use crate::domain::session_guard::{
    DEFAULT_IDLE_MINUTES, DEFAULT_SESSION_MINUTES, IDLE_MINUTES, SESSION_MINUTES,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Current schema version. Bump it and append a step to [`MIGRATIONS`]
/// whenever the format changes.
pub const SETTINGS_VERSION: u32 = 3;

/// Upper bound for the settings file; anything larger is treated as corrupt.
pub const MAX_SETTINGS_BYTES: usize = 256 * 1024;
pub const MAX_CUSTOM_PROFILES: usize = 20;
pub const MAX_PROFILE_NAME: usize = 40;

/// `MIGRATIONS[i]` turns a version `i + 1` document into version `i + 2`.
/// Each step works on raw JSON so old formats never need Rust types.
type Migration = fn(Map<String, Value>) -> Map<String, Value>;
const MIGRATIONS: &[Migration] = &[v1_to_v2, v2_to_v3];

/// v2 added session limits, the global hotkey and the tray behaviour. Old
/// files get the defaults explicitly, so a downgrade-then-upgrade cycle or a
/// hand-edited file behaves the same as a fresh install.
fn v1_to_v2(mut m: Map<String, Value>) -> Map<String, Value> {
    m.entry("sessionLimitMinutes")
        .or_insert(Value::from(DEFAULT_SESSION_MINUTES));
    m.entry("idleMinutes")
        .or_insert(Value::from(DEFAULT_IDLE_MINUTES));
    m.entry("hotkey").or_insert(Value::Null);
    m.entry("closeToTray").or_insert(Value::Bool(true));
    m.insert("version".into(), Value::from(2));
    m
}

/// v3 added the clipboard, always-on-top and borderless options (inside
/// `lastOptions` and every custom profile) and the start-up behaviour. Old
/// files get the safe defaults explicitly: clipboard sync off.
fn v2_to_v3(mut m: Map<String, Value>) -> Map<String, Value> {
    fn add_option_defaults(v: &mut Value) {
        if let Value::Object(o) = v {
            o.entry("clipboardSync").or_insert(Value::Bool(false));
            o.entry("alwaysOnTop").or_insert(Value::Bool(false));
            o.entry("borderless").or_insert(Value::Bool(false));
        }
    }
    if let Some(o) = m.get_mut("lastOptions") {
        add_option_defaults(o);
    }
    if let Some(Value::Array(profiles)) = m.get_mut("profiles") {
        for p in profiles {
            if let Some(o) = p.get_mut("options") {
                add_option_defaults(o);
            }
        }
    }
    m.entry("startInTray").or_insert(Value::Bool(false));
    m.entry("mirrorOnStart").or_insert(Value::Bool(false));
    m.insert("version".into(), Value::from(3));
    m
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    De,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinProfile {
    Fast,
    Best,
    Battery,
}

impl BuiltinProfile {
    pub const ALL: [Self; 3] = [Self::Fast, Self::Best, Self::Battery];

    pub fn id(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Best => "best",
            Self::Battery => "battery",
        }
    }

    pub fn options(self) -> MirrorOptions {
        match self {
            // Low latency: moderate resolution and bit rate, high frame rate.
            Self::Fast => MirrorOptions {
                max_size: Some(1280),
                video_bit_rate_kbps: 4_000,
                max_fps: Some(60),
                turn_screen_off: false,
                stay_awake: true,
                audio: true,
                input_mode: InputMode::Sdk,
                clipboard_sync: false,
                always_on_top: false,
                borderless: false,
            },
            // Native resolution, high bit rate and frame rate.
            Self::Best => MirrorOptions {
                max_size: None,
                video_bit_rate_kbps: 16_000,
                max_fps: Some(120),
                turn_screen_off: false,
                stay_awake: true,
                audio: true,
                input_mode: InputMode::Sdk,
                clipboard_sync: false,
                always_on_top: false,
                borderless: false,
            },
            // Phone display off, small stream, no audio.
            Self::Battery => MirrorOptions {
                max_size: Some(1024),
                video_bit_rate_kbps: 2_000,
                max_fps: Some(30),
                turn_screen_off: true,
                stay_awake: false,
                audio: false,
                input_mode: InputMode::Sdk,
                clipboard_sync: false,
                always_on_top: false,
                borderless: false,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomProfile {
    /// `c-` followed by 8 lowercase hex digits.
    pub id: String,
    pub name: String,
    pub options: MirrorOptions,
}

/// A binary from `PATH` that the user explicitly trusted (variant b).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrustedFile {
    /// Canonical absolute path.
    pub path: String,
    /// SHA-256 at the time of confirmation (lowercase hex).
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PathTrust {
    pub adb: TrustedFile,
    pub scrcpy: TrustedFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    /// `None` = follow the system language.
    pub language: Option<Language>,
    /// Built-in id, custom profile id or `None` (manually adjusted options).
    pub active_profile: Option<String>,
    pub last_options: MirrorOptions,
    pub profiles: Vec<CustomProfile>,
    pub path_binaries: Option<PathTrust>,
    /// Maximum length of one mirroring session.
    pub session_limit_minutes: u32,
    /// Disconnect wireless devices after this long without mirroring or app use.
    pub idle_minutes: u32,
    /// Global start/stop shortcut, e.g. `Ctrl+Alt+M`; `None` = off.
    pub hotkey: Option<String>,
    /// Closing the window keeps the app running in the tray.
    pub close_to_tray: bool,
    /// Start hidden in the tray (only honoured if a tray exists).
    pub start_in_tray: bool,
    /// At start, mirror automatically if exactly one device is ready. Never
    /// connects wireless devices by itself.
    pub mirror_on_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            language: None,
            active_profile: None,
            last_options: MirrorOptions::default(),
            profiles: Vec::new(),
            path_binaries: None,
            session_limit_minutes: DEFAULT_SESSION_MINUTES,
            idle_minutes: DEFAULT_IDLE_MINUTES,
            hotkey: None,
            close_to_tray: true,
            start_in_tray: false,
            mirror_on_start: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOutcome {
    /// Loaded; `invalid_fields` lists fields that were reset to defaults.
    Loaded {
        settings: Box<Settings>,
        invalid_fields: Vec<String>,
        migrated_from: Option<u32>,
    },
    /// Not JSON, not an object, too large or without a usable version.
    Corrupt,
    /// Written by a newer app version: must not be overwritten.
    TooNew { version: u32 },
}

pub fn is_valid_profile_id(id: &str) -> bool {
    id.len() == 10
        && id.starts_with("c-")
        && id[2..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Trims and checks a profile name: 1–40 characters, no control characters.
pub fn clean_profile_name(name: &str) -> Option<String> {
    let name = name.trim();
    let len = name.chars().count();
    if len == 0 || len > MAX_PROFILE_NAME || name.chars().any(char::is_control) {
        return None;
    }
    Some(name.to_owned())
}

fn in_range(v: u32, (lo, hi): (u32, u32)) -> bool {
    (lo..=hi).contains(&v)
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_trusted(f: &TrustedFile) -> bool {
    is_sha256_hex(&f.sha256)
        && !f.path.is_empty()
        && f.path.len() <= 4096
        && !f.path.chars().any(char::is_control)
        && std::path::Path::new(&f.path).is_absolute()
}

impl Settings {
    /// True if `id` names a built-in or an existing custom profile.
    pub fn profile_exists(&self, id: &str) -> bool {
        BuiltinProfile::ALL.iter().any(|b| b.id() == id) || self.profiles.iter().any(|p| p.id == id)
    }

    /// Full validation, used before every save.
    pub fn validate(&self) -> Result<(), &'static str> {
        self.last_options.validate().map_err(|_| "lastOptions")?;
        if self.profiles.len() > MAX_CUSTOM_PROFILES {
            return Err("profiles");
        }
        let mut seen = std::collections::HashSet::new();
        for p in &self.profiles {
            let name_ok = clean_profile_name(&p.name).as_deref() == Some(p.name.as_str());
            if !is_valid_profile_id(&p.id)
                || !name_ok
                || p.options.validate().is_err()
                || !seen.insert(p.id.as_str())
            {
                return Err("profiles");
            }
        }
        if let Some(a) = &self.active_profile {
            if !self.profile_exists(a) {
                return Err("activeProfile");
            }
        }
        if let Some(t) = &self.path_binaries {
            if !valid_trusted(&t.adb) || !valid_trusted(&t.scrcpy) {
                return Err("pathBinaries");
            }
        }
        if !in_range(self.session_limit_minutes, SESSION_MINUTES) {
            return Err("sessionLimitMinutes");
        }
        if !in_range(self.idle_minutes, IDLE_MINUTES) {
            return Err("idleMinutes");
        }
        if let Some(h) = &self.hotkey {
            if hotkey::normalize(h).as_deref() != Some(h.as_str()) {
                return Err("hotkey");
            }
        }
        Ok(())
    }
}

/// Parses a settings document. Never panics, never returns field values.
pub fn load(text: &str) -> LoadOutcome {
    load_with(text, SETTINGS_VERSION, MIGRATIONS)
}

fn load_with(text: &str, current: u32, migrations: &[Migration]) -> LoadOutcome {
    if text.len() > MAX_SETTINGS_BYTES {
        return LoadOutcome::Corrupt;
    }
    let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(text) else {
        return LoadOutcome::Corrupt;
    };
    let version = match obj.get("version").and_then(Value::as_u64) {
        Some(v) if v >= 1 => u32::try_from(v).unwrap_or(u32::MAX),
        _ => return LoadOutcome::Corrupt,
    };
    if version > current {
        return LoadOutcome::TooNew { version };
    }
    let migrated_from = (version < current).then_some(version);
    for step in migrations
        .iter()
        .skip(usize::try_from(version - 1).unwrap_or(usize::MAX))
    {
        obj = step(obj);
    }
    let (settings, invalid_fields) = from_object(&obj);
    LoadOutcome::Loaded {
        settings: Box::new(settings),
        invalid_fields,
        migrated_from,
    }
}

/// Reads each field on its own; invalid ones keep their default.
fn from_object(obj: &Map<String, Value>) -> (Settings, Vec<String>) {
    let mut s = Settings::default();
    let mut invalid = Vec::new();

    fn field<T: serde::de::DeserializeOwned>(
        obj: &Map<String, Value>,
        name: &str,
        invalid: &mut Vec<String>,
    ) -> Option<T> {
        let v = obj.get(name)?;
        match serde_json::from_value::<T>(v.clone()) {
            Ok(x) => Some(x),
            Err(_) => {
                invalid.push(name.to_owned());
                None
            }
        }
    }

    if let Some(l) = field::<Option<Language>>(obj, "language", &mut invalid) {
        s.language = l;
    }
    if let Some(o) = field::<MirrorOptions>(obj, "lastOptions", &mut invalid) {
        if o.validate().is_ok() {
            s.last_options = o;
        } else {
            invalid.push("lastOptions".into());
        }
    }
    if let Some(list) = field::<Vec<Value>>(obj, "profiles", &mut invalid) {
        let mut bad = false;
        for v in list {
            match serde_json::from_value::<CustomProfile>(v) {
                Ok(p)
                    if is_valid_profile_id(&p.id)
                        && clean_profile_name(&p.name).as_deref() == Some(p.name.as_str())
                        && p.options.validate().is_ok()
                        && !s.profiles.iter().any(|x| x.id == p.id)
                        && s.profiles.len() < MAX_CUSTOM_PROFILES =>
                {
                    s.profiles.push(p);
                }
                _ => bad = true,
            }
        }
        if bad {
            invalid.push("profiles".into());
        }
    }
    if let Some(a) = field::<Option<String>>(obj, "activeProfile", &mut invalid) {
        match a {
            Some(id) if s.profile_exists(&id) => s.active_profile = Some(id),
            Some(_) => invalid.push("activeProfile".into()),
            None => {}
        }
    }
    if let Some(t) = field::<Option<PathTrust>>(obj, "pathBinaries", &mut invalid) {
        match t {
            Some(t) if valid_trusted(&t.adb) && valid_trusted(&t.scrcpy) => {
                s.path_binaries = Some(t);
            }
            Some(_) => invalid.push("pathBinaries".into()),
            None => {}
        }
    }
    if let Some(v) = field::<u32>(obj, "sessionLimitMinutes", &mut invalid) {
        if in_range(v, SESSION_MINUTES) {
            s.session_limit_minutes = v;
        } else {
            invalid.push("sessionLimitMinutes".into());
        }
    }
    if let Some(v) = field::<u32>(obj, "idleMinutes", &mut invalid) {
        if in_range(v, IDLE_MINUTES) {
            s.idle_minutes = v;
        } else {
            invalid.push("idleMinutes".into());
        }
    }
    if let Some(Some(h)) = field::<Option<String>>(obj, "hotkey", &mut invalid) {
        match hotkey::normalize(&h) {
            Some(n) => s.hotkey = Some(n),
            None => invalid.push("hotkey".into()),
        }
    }
    if let Some(b) = field::<bool>(obj, "closeToTray", &mut invalid) {
        s.close_to_tray = b;
    }
    if let Some(b) = field::<bool>(obj, "startInTray", &mut invalid) {
        s.start_in_tray = b;
    }
    if let Some(b) = field::<bool>(obj, "mirrorOnStart", &mut invalid) {
        s.mirror_on_start = b;
    }
    invalid.dedup();
    (s, invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute path that is valid on the current OS (`C:\\…` on Windows).
    fn abs_path(name: &str) -> String {
        let base = if cfg!(windows) {
            "C:\\tools"
        } else {
            "/usr/bin"
        };
        std::path::Path::new(base)
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    fn loaded(text: &str) -> (Settings, Vec<String>) {
        match load(text) {
            LoadOutcome::Loaded {
                settings,
                invalid_fields,
                ..
            } => (*settings, invalid_fields),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn builtin_profiles_are_valid() {
        for p in BuiltinProfile::ALL {
            assert!(p.options().validate().is_ok(), "{p:?}");
        }
    }

    #[test]
    fn roundtrip() {
        let mut s = Settings {
            language: Some(Language::En),
            active_profile: Some("c-0123abcd".into()),
            ..Settings::default()
        };
        s.profiles.push(CustomProfile {
            id: "c-0123abcd".into(),
            name: "Spiele".into(),
            options: BuiltinProfile::Fast.options(),
        });
        s.path_binaries = Some(PathTrust {
            adb: TrustedFile {
                path: abs_path("adb"),
                sha256: "a".repeat(64),
            },
            scrcpy: TrustedFile {
                path: abs_path("scrcpy"),
                sha256: "b".repeat(64),
            },
        });
        assert_eq!(s.validate(), Ok(()));
        let text = serde_json::to_string(&s).unwrap_or_default();
        let (back, invalid) = loaded(&text);
        assert!(invalid.is_empty(), "{invalid:?}");
        assert_eq!(back, s);
    }

    #[test]
    fn corrupt_inputs() {
        for t in [
            "",
            "not json",
            "[]",
            "{}",
            r#"{"version":0}"#,
            r#"{"version":"1"}"#,
            r#"{"version":-1}"#,
        ] {
            assert_eq!(load(t), LoadOutcome::Corrupt, "{t}");
        }
        let huge = format!(
            r#"{{"version":1,"x":"{}"}}"#,
            "a".repeat(MAX_SETTINGS_BYTES)
        );
        assert_eq!(load(&huge), LoadOutcome::Corrupt);
    }

    #[test]
    fn newer_version_is_not_touched() {
        assert_eq!(
            load(r#"{"version":99,"language":"de"}"#),
            LoadOutcome::TooNew { version: 99 }
        );
    }

    #[test]
    fn invalid_fields_fall_back_individually() {
        let text = r#"{
            "version": 1,
            "language": "fr",
            "lastOptions": {"maxSize": 99999, "videoBitRateKbps": 8000, "maxFps": 60,
                "turnScreenOff": false, "stayAwake": true, "audio": true, "inputMode": "sdk"},
            "profiles": [
                {"id": "c-0000000a", "name": "Gut", "options": {"maxSize": null,
                  "videoBitRateKbps": 8000, "maxFps": null, "turnScreenOff": false,
                  "stayAwake": true, "audio": true, "inputMode": "uhid"}},
                {"id": "../../etc", "name": "Böse", "options": {}},
                {"id": "c-0000000b", "name": "\u0007", "options": {}}
            ],
            "activeProfile": "c-ffffffff",
            "pathBinaries": {"adb": {"path": "relative/adb", "sha256": "x"},
                             "scrcpy": {"path": "/usr/bin/scrcpy", "sha256": "y"}},
            "unknownFutureField": 1
        }"#;
        let (s, invalid) = loaded(text);
        assert_eq!(s.language, None);
        assert_eq!(s.last_options, MirrorOptions::default());
        assert_eq!(s.profiles.len(), 1);
        assert_eq!(s.profiles[0].name, "Gut");
        assert_eq!(s.active_profile, None);
        assert_eq!(s.path_binaries, None);
        for f in [
            "language",
            "lastOptions",
            "profiles",
            "activeProfile",
            "pathBinaries",
        ] {
            assert!(invalid.iter().any(|x| x == f), "{f} in {invalid:?}");
        }
        // Reported names are field names only, never values.
        assert!(!invalid.iter().any(|x| x.contains("etc")));
    }

    #[test]
    fn migrations_run_in_order_from_the_stored_version() {
        // Simulated history: v1 called the field "lang", v2 renamed it,
        // v3 stores "language" (current format).
        fn v1_to_v2(mut m: Map<String, Value>) -> Map<String, Value> {
            if let Some(v) = m.remove("lang") {
                m.insert("uiLanguage".into(), v);
            }
            m
        }
        fn v2_to_v3(mut m: Map<String, Value>) -> Map<String, Value> {
            if let Some(v) = m.remove("uiLanguage") {
                m.insert("language".into(), v);
            }
            m
        }
        let steps: &[Migration] = &[v1_to_v2, v2_to_v3];
        for (text, from) in [
            (r#"{"version":1,"lang":"en"}"#, Some(1)),
            (r#"{"version":2,"uiLanguage":"en"}"#, Some(2)),
            (r#"{"version":3,"language":"en"}"#, None),
        ] {
            match load_with(text, 3, steps) {
                LoadOutcome::Loaded {
                    settings,
                    migrated_from,
                    ..
                } => {
                    assert_eq!(settings.language, Some(Language::En), "{text}");
                    assert_eq!(migrated_from, from);
                    assert_eq!(settings.version, SETTINGS_VERSION);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn v1_files_are_migrated_with_defaults() {
        let text = r#"{"version":1,"language":"en","activeProfile":"fast"}"#;
        match load(text) {
            LoadOutcome::Loaded {
                settings,
                invalid_fields,
                migrated_from,
            } => {
                assert_eq!(migrated_from, Some(1));
                assert!(invalid_fields.is_empty(), "{invalid_fields:?}");
                assert_eq!(settings.version, SETTINGS_VERSION);
                assert_eq!(settings.language, Some(Language::En));
                assert_eq!(settings.session_limit_minutes, 60);
                assert_eq!(settings.idle_minutes, 15);
                assert_eq!(settings.hotkey, None);
                assert!(settings.close_to_tray);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn v2_files_with_old_shaped_options_and_profiles_still_load() {
        let text = r#"{"version":2,"language":"de","activeProfile":"c-0123abcd",
            "lastOptions":{"maxSize":1280,"videoBitRateKbps":4000,"maxFps":60,
              "turnScreenOff":false,"stayAwake":true,"audio":true,"inputMode":"sdk"},
            "profiles":[{"id":"c-0123abcd","name":"Mein Profil","options":
              {"maxSize":null,"videoBitRateKbps":8000,"maxFps":null,
               "turnScreenOff":true,"stayAwake":false,"audio":false,"inputMode":"uhid"}}],
            "sessionLimitMinutes":30,"idleMinutes":10,"hotkey":"Ctrl+Alt+M","closeToTray":false}"#;
        match load(text) {
            LoadOutcome::Loaded {
                settings,
                invalid_fields,
                migrated_from,
            } => {
                assert_eq!(migrated_from, Some(2));
                assert!(invalid_fields.is_empty(), "{invalid_fields:?}");
                assert_eq!(settings.version, SETTINGS_VERSION);
                assert_eq!(settings.profiles.len(), 1);
                assert_eq!(settings.active_profile.as_deref(), Some("c-0123abcd"));
                assert_eq!(settings.session_limit_minutes, 30);
                assert!(!settings.close_to_tray);
                // Safe defaults for everything new.
                for o in [&settings.last_options, &settings.profiles[0].options] {
                    assert!(!o.clipboard_sync && !o.always_on_top && !o.borderless);
                }
                assert!(!settings.start_in_tray && !settings.mirror_on_start);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn startup_flags_are_validated() {
        let (s, invalid) = loaded(r#"{"version":3,"startInTray":"yes","mirrorOnStart":true}"#);
        assert!(!s.start_in_tray);
        assert!(s.mirror_on_start);
        assert_eq!(invalid, vec!["startInTray".to_owned()]);
    }

    #[test]
    fn limits_and_hotkey_are_validated() {
        let (s, invalid) = loaded(
            r#"{"version":2,"sessionLimitMinutes":1,"idleMinutes":9999,
                "hotkey":"M","closeToTray":"yes"}"#,
        );
        assert_eq!(s.session_limit_minutes, 60);
        assert_eq!(s.idle_minutes, 15);
        assert_eq!(s.hotkey, None);
        assert!(s.close_to_tray);
        for f in [
            "sessionLimitMinutes",
            "idleMinutes",
            "hotkey",
            "closeToTray",
        ] {
            assert!(invalid.iter().any(|x| x == f), "{f} in {invalid:?}");
        }
        // Valid values are kept; the hotkey is stored in canonical form.
        let (s, invalid) = loaded(
            r#"{"version":2,"sessionLimitMinutes":120,"idleMinutes":5,
                "hotkey":"alt+ctrl+m","closeToTray":false}"#,
        );
        assert!(invalid.is_empty());
        assert_eq!(s.session_limit_minutes, 120);
        assert_eq!(s.idle_minutes, 5);
        assert_eq!(s.hotkey.as_deref(), Some("Ctrl+Alt+M"));
        assert!(!s.close_to_tray);
        assert_eq!(s.validate(), Ok(()));
        let bad = Settings {
            hotkey: Some("alt+ctrl+m".into()),
            ..Settings::default()
        };
        assert_eq!(bad.validate(), Err("hotkey"));
    }

    #[test]
    fn profile_rules() {
        assert!(is_valid_profile_id("c-0123abcd"));
        for bad in ["c-0123ABCD", "c-123", "fast", "x-0123abcd", "c-0123abcz"] {
            assert!(!is_valid_profile_id(bad), "{bad}");
        }
        assert_eq!(clean_profile_name("  Film  ").as_deref(), Some("Film"));
        assert_eq!(clean_profile_name(""), None);
        assert_eq!(clean_profile_name("a\nb"), None);
        assert_eq!(clean_profile_name(&"x".repeat(41)), None);
        assert!(clean_profile_name(&"ä".repeat(40)).is_some());
    }

    #[test]
    fn active_profile_must_exist() {
        let s = Settings {
            active_profile: Some("best".into()),
            ..Settings::default()
        };
        assert_eq!(s.validate(), Ok(()));
        let s = Settings {
            active_profile: Some("c-00000000".into()),
            ..Settings::default()
        };
        assert_eq!(s.validate(), Err("activeProfile"));
    }
}
