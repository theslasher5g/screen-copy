//! Settings service: loads `settings.json` once at start, applies validated
//! changes and writes them back atomically.

use crate::domain::errors::AppError;
use crate::domain::scrcpy_args::MirrorOptions;
use crate::domain::settings::{
    self, clean_profile_name, CustomProfile, Language, LoadOutcome, PathTrust, Settings,
    MAX_CUSTOM_PROFILES,
};
use crate::infra::binaries::hex;
use crate::infra::settings_file::{FileRead, SettingsFile};
use serde::Serialize;
use std::sync::Mutex;

/// What happened while loading; shown once in the UI. Never contains values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SettingsNotice {
    /// The file was unusable; it was moved aside and defaults are used.
    Corrupt { backed_up: bool },
    /// Written by a newer version: used defaults, changes are not saved.
    TooNew,
    /// Some fields were invalid and were reset.
    InvalidFields { fields: Vec<String> },
    /// Upgraded from an older format.
    Migrated { from: u32 },
}

pub struct SettingsService {
    file: Option<SettingsFile>,
    writable: bool,
    notice: Option<SettingsNotice>,
    current: Mutex<Settings>,
}

fn new_profile_id() -> Result<String, AppError> {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).map_err(|_| AppError::Internal)?;
    Ok(format!("c-{}", hex(&b)))
}

impl SettingsService {
    /// Loads settings from `file`. `None` (no config dir) = memory only.
    pub fn open(file: Option<SettingsFile>) -> Self {
        let Some(file) = file else {
            return Self {
                file: None,
                writable: false,
                notice: None,
                current: Mutex::new(Settings::default()),
            };
        };
        let outcome = match file.read() {
            FileRead::Missing => None,
            FileRead::Text(t) => Some(settings::load(&t)),
            FileRead::Unusable => Some(LoadOutcome::Corrupt),
        };
        let (current, notice, writable, rewrite) = match outcome {
            None => (Settings::default(), None, true, false),
            Some(LoadOutcome::Loaded {
                settings,
                invalid_fields,
                migrated_from,
            }) => {
                let notice = if !invalid_fields.is_empty() {
                    Some(SettingsNotice::InvalidFields {
                        fields: invalid_fields,
                    })
                } else {
                    migrated_from.map(|from| SettingsNotice::Migrated { from })
                };
                let rewrite = notice.is_some();
                (*settings, notice, true, rewrite)
            }
            Some(LoadOutcome::Corrupt) => {
                let backed_up = file.quarantine();
                (
                    Settings::default(),
                    Some(SettingsNotice::Corrupt { backed_up }),
                    backed_up,
                    false,
                )
            }
            Some(LoadOutcome::TooNew { .. }) => (
                Settings::default(),
                Some(SettingsNotice::TooNew),
                false,
                false,
            ),
        };
        let svc = Self {
            file: Some(file),
            writable,
            notice,
            current: Mutex::new(current),
        };
        if rewrite {
            // Persist the migrated / repaired form right away.
            if let Ok(s) = svc.current.lock() {
                let _ = svc.save(&s);
            }
        }
        svc
    }

    pub fn get(&self) -> Settings {
        self.current.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn notice(&self) -> Option<SettingsNotice> {
        self.notice.clone()
    }

    pub fn is_persistent(&self) -> bool {
        self.file.is_some() && self.writable
    }

    fn save(&self, s: &Settings) -> Result<(), AppError> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if !self.writable {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(s).map_err(|_| AppError::Internal)?;
        file.write(&text).map_err(|_| AppError::SettingsNotSaved)
    }

    /// Applies `f` to a copy, validates, saves, then commits. Nothing
    /// changes if any step fails.
    pub fn update<T>(
        &self,
        f: impl FnOnce(&mut Settings) -> Result<T, AppError>,
    ) -> Result<(Settings, T), AppError> {
        let mut guard = self.current.lock().map_err(|_| AppError::Internal)?;
        let mut next = guard.clone();
        let out = f(&mut next)?;
        next.validate().map_err(|field| AppError::InvalidInput {
            field: field.into(),
        })?;
        if next != *guard {
            self.save(&next)?;
            *guard = next.clone();
        }
        Ok((next, out))
    }

    pub fn set_language(&self, lang: Option<Language>) -> Result<Settings, AppError> {
        self.update(|s| {
            s.language = lang;
            Ok(())
        })
        .map(|(s, ())| s)
    }

    /// Remembers the options last used for mirroring and the profile they
    /// came from (`None` = adjusted by hand).
    pub fn set_mirror_selection(
        &self,
        profile: Option<String>,
        options: &MirrorOptions,
    ) -> Result<Settings, AppError> {
        options.validate().map_err(|e| AppError::InvalidInput {
            field: e.field.into(),
        })?;
        self.update(|s| {
            s.active_profile = profile;
            s.last_options = options.clone();
            Ok(())
        })
        .map(|(s, ())| s)
    }

    pub fn save_profile(
        &self,
        name: &str,
        options: &MirrorOptions,
    ) -> Result<(Settings, CustomProfile), AppError> {
        let invalid = |field: &str| AppError::InvalidInput {
            field: field.into(),
        };
        let name = clean_profile_name(name).ok_or_else(|| invalid("profileName"))?;
        options.validate().map_err(|e| invalid(e.field))?;
        self.update(|s| {
            if s.profiles.len() >= MAX_CUSTOM_PROFILES {
                return Err(invalid("profiles"));
            }
            if s.profiles
                .iter()
                .any(|p| p.name.to_lowercase() == name.to_lowercase())
            {
                return Err(invalid("profileName"));
            }
            let mut id = new_profile_id()?;
            while s.profiles.iter().any(|p| p.id == id) {
                id = new_profile_id()?;
            }
            let p = CustomProfile {
                id,
                name,
                options: options.clone(),
            };
            s.profiles.push(p.clone());
            s.active_profile = Some(p.id.clone());
            s.last_options = p.options.clone();
            Ok(p)
        })
    }

    pub fn delete_profile(&self, id: &str) -> Result<Settings, AppError> {
        self.update(|s| {
            let before = s.profiles.len();
            s.profiles.retain(|p| p.id != id);
            if s.profiles.len() == before {
                return Err(AppError::InvalidInput {
                    field: "profileId".into(),
                });
            }
            if s.active_profile.as_deref() == Some(id) {
                s.active_profile = None;
            }
            Ok(())
        })
        .map(|(s, ())| s)
    }

    pub fn set_limits(
        &self,
        session_minutes: u32,
        idle_minutes: u32,
    ) -> Result<Settings, AppError> {
        self.update(|s| {
            s.session_limit_minutes = session_minutes;
            s.idle_minutes = idle_minutes;
            Ok(())
        })
        .map(|(s, ())| s)
    }

    /// `None` switches the hotkey off; otherwise the canonical form is stored.
    pub fn set_hotkey(&self, hotkey: Option<&str>) -> Result<Settings, AppError> {
        let normalized =
            match hotkey {
                Some(h) => Some(crate::domain::hotkey::normalize(h).ok_or_else(|| {
                    AppError::InvalidInput {
                        field: "hotkey".into(),
                    }
                })?),
                None => None,
            };
        self.update(|s| {
            s.hotkey = normalized;
            Ok(())
        })
        .map(|(s, ())| s)
    }

    pub fn set_close_to_tray(&self, on: bool) -> Result<Settings, AppError> {
        self.update(|s| {
            s.close_to_tray = on;
            Ok(())
        })
        .map(|(s, ())| s)
    }

    pub fn set_startup(
        &self,
        start_in_tray: bool,
        mirror_on_start: bool,
    ) -> Result<Settings, AppError> {
        self.update(|s| {
            s.start_in_tray = start_in_tray;
            s.mirror_on_start = mirror_on_start;
            Ok(())
        })
        .map(|(s, ())| s)
    }

    pub fn set_path_trust(&self, trust: Option<PathTrust>) -> Result<Settings, AppError> {
        self.update(|s| {
            s.path_binaries = trust;
            Ok(())
        })
        .map(|(s, ())| s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::settings::BuiltinProfile;
    use crate::testutil::TempDir;
    use std::fs;

    fn open(t: &TempDir) -> SettingsService {
        SettingsService::open(Some(SettingsFile::new(&t.0)))
    }

    #[test]
    fn fresh_start_uses_defaults_and_persists_changes() {
        let t = TempDir::new("svc-fresh");
        let s = open(&t);
        assert_eq!(s.get(), Settings::default());
        assert_eq!(s.notice(), None);
        assert!(s.set_language(Some(Language::En)).is_ok());
        let again = open(&t);
        assert_eq!(again.get().language, Some(Language::En));
    }

    #[test]
    fn corrupt_file_is_moved_aside() {
        let t = TempDir::new("svc-corrupt");
        let _ = fs::write(t.0.join("settings.json"), "{ broken");
        let s = open(&t);
        assert_eq!(
            s.notice(),
            Some(SettingsNotice::Corrupt { backed_up: true })
        );
        assert!(s.set_language(Some(Language::De)).is_ok());
        let names: Vec<String> = fs::read_dir(&t.0)
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        assert!(names.iter().any(|n| n.starts_with("settings.corrupt-")));
        assert!(names.iter().any(|n| n == "settings.json"));
    }

    #[test]
    fn newer_file_is_never_overwritten() {
        let t = TempDir::new("svc-new");
        let original = r#"{"version":42,"language":"en"}"#;
        let _ = fs::write(t.0.join("settings.json"), original);
        let s = open(&t);
        assert_eq!(s.notice(), Some(SettingsNotice::TooNew));
        assert!(!s.is_persistent());
        assert!(s.set_language(Some(Language::De)).is_ok());
        assert_eq!(
            fs::read_to_string(t.0.join("settings.json"))
                .ok()
                .as_deref(),
            Some(original)
        );
    }

    #[test]
    fn invalid_fields_are_repaired_on_disk() {
        let t = TempDir::new("svc-repair");
        let _ = fs::write(
            t.0.join("settings.json"),
            r#"{"version":1,"language":"xx","activeProfile":"best"}"#,
        );
        let s = open(&t);
        assert_eq!(
            s.notice(),
            Some(SettingsNotice::InvalidFields {
                fields: vec!["language".into()]
            })
        );
        assert_eq!(s.get().active_profile.as_deref(), Some("best"));
        let text = fs::read_to_string(t.0.join("settings.json")).unwrap_or_default();
        assert!(!text.contains("xx"));
    }

    #[test]
    fn profiles_lifecycle() {
        let t = TempDir::new("svc-prof");
        let s = open(&t);
        let opts = BuiltinProfile::Battery.options();
        let (_, p) = s
            .save_profile("  Kino ", &opts)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.name, "Kino");
        assert_eq!(s.get().active_profile.as_deref(), Some(p.id.as_str()));
        // Duplicate names (case-insensitive) and invalid names are rejected.
        assert!(matches!(
            s.save_profile("kino", &opts),
            Err(AppError::InvalidInput { .. })
        ));
        assert!(s.save_profile("\u{7}", &opts).is_err());
        let mut bad = opts.clone();
        bad.video_bit_rate_kbps = 1;
        assert!(s.save_profile("Bad", &bad).is_err());

        assert!(s.delete_profile(&p.id).is_ok());
        assert_eq!(s.get().active_profile, None);
        assert!(s.delete_profile(&p.id).is_err());
    }

    #[test]
    fn profile_limit() {
        let t = TempDir::new("svc-limit");
        let s = open(&t);
        let o = MirrorOptions::default();
        for i in 0..MAX_CUSTOM_PROFILES {
            assert!(s.save_profile(&format!("P{i}"), &o).is_ok());
        }
        assert!(matches!(
            s.save_profile("one more", &o),
            Err(AppError::InvalidInput { field }) if field == "profiles"
        ));
    }

    #[test]
    fn mirror_selection_is_validated() {
        let t = TempDir::new("svc-sel");
        let s = open(&t);
        let o = BuiltinProfile::Fast.options();
        assert!(s.set_mirror_selection(Some("fast".into()), &o).is_ok());
        assert!(s
            .set_mirror_selection(Some("c-deadbeef".into()), &o)
            .is_err());
        let mut bad = o;
        bad.max_fps = Some(1000);
        assert!(s.set_mirror_selection(None, &bad).is_err());
        assert_eq!(s.get().active_profile.as_deref(), Some("fast"));
    }

    #[test]
    fn memory_only_without_config_dir() {
        let s = SettingsService::open(None);
        assert!(!s.is_persistent());
        assert!(s.set_language(Some(Language::En)).is_ok());
        assert_eq!(s.get().language, Some(Language::En));
    }
}
