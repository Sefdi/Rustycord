//! Backup & Restore: reads an Equicord or Vencord settings backup and our own export, writes our own export.
//!
//! An Equicord "Backup & Restore" file is `{ settings, quickCss, dataStore }` (Vencord's `exportSettings` in
//! `src/utils/settingsSync.ts`); a settings-only export is the `settings` object alone. Its `settings.plugins` maps a
//! plugin's name to `{ enabled, ...its settings }`. Only that part is read: Quick CSS and themes have no equivalent
//! here, and the data store holds other services' login tokens and logs, which are never copied.

use super::registry::def;
use super::state::State;
use serde_json::{Map, Value, json};

/// The `format` field of our own export.
const FORMAT: &str = "rustycord-plugins";
const LEGACY_FORMAT: &str = "gravecord-plugins";
const VERSION: u64 = 1;
const LOCAL_PREFERENCES: &str =
    "credentials, connection settings, and features that require local opt-in";

/// The one data store key an import reads (VoiceStats' `storageKey`).
const VOICE_TOTALS_KEY: &str = "VoiceStats_totals";

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Report {
    /// Ported plugins the file set, and how many of them it turned on.
    pub ported: Vec<&'static str>,
    pub turned_on: usize,
    /// Plugins the file turns on that are not ported yet. Their settings are kept (as are those of the ones it has
    /// off, `kept_off` of them), so a later port starts from them.
    pub kept: Vec<String>,
    pub kept_off: usize,
    /// `Plugin.setting` values the file had that cannot be that setting's (left at what they were).
    pub invalid: Vec<String>,
    /// Parts of the file that were not read.
    pub skipped: Vec<&'static str>,
    /// VoiceStats' totals from the data store (`VoiceStats_totals`, user id to seconds), for the caller to keep.
    pub voice_totals: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImportError {
    /// Not a backup of any kind this reads.
    NotABackup,
    /// Our format, from a newer version of the app.
    NewerVersion(u64),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::NotABackup => formatter.write_str("This file is not a plugin backup."),
            ImportError::NewerVersion(version) => write!(
                formatter,
                "This backup was made by a newer version (format {version})."
            ),
        }
    }
}

/// Our own export of the plugin state.
pub(crate) fn export(state: &State) -> Value {
    let mut portable = state.clone();
    for (id, entry) in &mut portable.plugins {
        entry
            .settings
            .retain(|key, value| !local_setting(id, key) && filter_value(value));
    }
    let mut value = portable.to_value();
    if let Some(object) = value.as_object_mut() {
        object.insert("format".to_owned(), json!(FORMAT));
        object.insert("version".to_owned(), json!(VERSION));
    }
    value
}

/// Applies a backup to `state`. Plugins the file names replace their entries; plugins it does not name are left as
/// they are.
pub(crate) fn import(state: &mut State, file: &Value) -> Result<Report, ImportError> {
    if matches!(
        file.get("format").and_then(Value::as_str),
        Some(FORMAT | LEGACY_FORMAT)
    ) {
        let version = file.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version > VERSION {
            return Err(ImportError::NewerVersion(version));
        }
        return Ok(import_ours(state, file));
    }
    // A whole backup carries `settings`; a settings-only export is that object itself.
    let settings = match file.get("settings") {
        Some(settings) if settings.get("plugins").is_some() => settings,
        _ => file,
    };
    let Some(plugins) = settings.get("plugins").and_then(Value::as_object) else {
        return Err(ImportError::NotABackup);
    };
    let mut report = Report::default();
    for (id, entry) in plugins {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let enabled = entry.get("enabled").and_then(Value::as_bool);
        let favorite = entry.get("isFavorite").and_then(Value::as_bool);
        let settings: Map<String, Value> = entry
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "enabled" | "isFavorite"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        apply(state, &mut report, id, enabled, favorite, settings);
    }
    if file
        .get("quickCss")
        .and_then(Value::as_str)
        .is_some_and(|css| !css.is_empty())
        || settings
            .get("enabledThemes")
            .and_then(Value::as_array)
            .is_some_and(|themes| !themes.is_empty())
        || settings
            .get("themeLinks")
            .and_then(Value::as_array)
            .is_some_and(|links| !links.is_empty())
    {
        report.skipped.push("Quick CSS and themes");
    }
    if let Some(store) = file.get("dataStore") {
        // The data store is a list of `[key, value]`. One key is read, by name: VoiceStats' totals (user ids and
        // seconds). Everything else there (logs, other services' logins) is never copied.
        report.voice_totals = store.as_array().and_then(|entries| {
            entries
                .iter()
                .find_map(|entry| match entry.as_array()?.as_slice() {
                    [key, value] if key.as_str() == Some(VOICE_TOTALS_KEY) && value.is_object() => {
                        Some(value.clone())
                    }
                    _ => None,
                })
        });
        if store.as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry[0].as_str() != Some(VOICE_TOTALS_KEY))
        }) {
            report
                .skipped
                .push("plugin data (logs and other services' logins)");
        }
    }
    report.ported.sort_unstable();
    report.kept.sort_unstable();
    report.invalid.sort_unstable();
    Ok(report)
}

fn import_ours(state: &mut State, file: &Value) -> Report {
    let theirs = State::from_value(file);
    let mut report = Report::default();
    match file.get("master").and_then(Value::as_bool) {
        Some(false) => state.master = false,
        Some(true) if !state.master => note_local_preferences(&mut report),
        _ => {}
    }
    for (id, entry) in theirs.plugins {
        apply(
            state,
            &mut report,
            &id,
            entry.enabled,
            Some(entry.favorite),
            entry.settings,
        );
    }
    report.ported.sort_unstable();
    report.kept.sort_unstable();
    report.invalid.sort_unstable();
    report
}

fn credential_name(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect();
    matches!(
        key.as_str(),
        "auth" | "authorization" | "key" | "passwd" | "sharexconfig"
    ) || [
        "token",
        "password",
        "secret",
        "apikey",
        "cookie",
        "credential",
        "session",
        "accesskey",
        "privatekey",
        "signature",
        "ezhostkey",
        "encryptinghostkey",
        "pixelvaultkey",
        "pixeldrainkey",
    ]
    .iter()
    .any(|word| key.contains(word))
}

fn filter_value(value: &mut Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.retain(|key, value| !credential_name(key) && filter_value(value));
        }
        Value::Array(items) => items.retain_mut(filter_value),
        Value::String(raw) => {
            if let Ok(url) = url::Url::parse(raw.trim())
                && url.has_host()
                && (!url.username().is_empty()
                    || url.password().is_some()
                    || url.query_pairs().any(|(key, _)| credential_name(&key)))
            {
                return false;
            }
        }
        _ => {}
    }
    true
}

fn local_setting(id: &str, key: &str) -> bool {
    credential_name(key)
        || match id {
            "BetterForwards" => matches!(key, "resendOnFail" | "forwardPreface"),
            "Decor" => key == "baseUrl",
            "FileUpload" => matches!(
                key,
                "serviceType"
                    | "serviceUrl"
                    | "folderId"
                    | "encryptingHostDomains"
                    | "s3Endpoint"
                    | "s3Bucket"
                    | "s3PublicUrl"
                    | "s3Prefix"
                    | "disableFallbacks"
                    | "bypassDiscordUpload"
                    | "bypassDiscordUploadOnlyOverLimit"
                    | "customDiscordFileSizeLimitMB"
                    | "fallbackOrder"
                    | "autoSend"
                    | "autoUploadPastedFiles"
                    | "webdavUrl"
                    | "webdavUsername"
                    | "webdavDirectory"
                    | "webdavServerType"
                    | "webdavShareType"
            ),
            "GlobalBadges" => key == "apiUrl",
            "HopOn" => matches!(key, "url" | "regex"),
            "InstantScreenshare" => matches!(key, "instantScreenshare" | "autoMute" | "autoDeafen"),
            "MessageLoggerEnhanced" => matches!(
                key,
                "saveMessages"
                    | "saveImages"
                    | "alwaysLogDirectMessages"
                    | "cacheMessagesFromServers"
                    | "whitelistedIds"
                    | "logsDir"
                    | "imageCacheDir"
            ),
            "MessageTranslate" | "Translate" => key == "autoTranslate",
            "MusicControls" => matches!(
                key,
                "showTidalControls" | "showTidalLyrics" | "websocketURL"
            ),
            "MusicRichPresence" => matches!(
                key,
                "scrobblerBackend"
                    | "instanceBaseURL"
                    | "instanceAPIBaseUrl"
                    | "username"
                    | "shareUsername"
            ),
            "Questify" => matches!(
                key,
                "allowChangingDangerousSettings"
                    | "autoCompleteQuestTypes"
                    | "autoEnrollQuests"
                    | "autoCompleteQuests"
                    | "autoCompleteQuestsSimultaneously"
                    | "resumeInterruptedQuests"
                    | "makeMobileVideoQuestsDesktopCompatible"
                    | "completeVideoQuestsQuicker"
                    | "hideNonAutoCompletableQuests"
            ),
            "RandomVoice" => matches!(key, "autoNavigate" | "autoCamera" | "autoStream"),
            "RichPresence" => {
                key == "enabled"
                    || key.ends_with("_enabled")
                    || key.ends_with("_serverUrl")
                    || key.ends_with("_username")
                    || key.ends_with("_userId")
                    || key.ends_with("_shareUsername")
            }
            "Timezones" => matches!(key, "databaseUrl" | "useDatabase" | "askedTimezone"),
            _ => false,
        }
}

fn requires_local_activation(id: &str) -> bool {
    matches!(
        id,
        "AlwaysTrust"
            | "Decor"
            | "FileUpload"
            | "FollowVoiceUser"
            | "GlobalBadges"
            | "HopOn"
            | "InstantScreenshare"
            | "MusicControls"
            | "MusicRichPresence"
            | "RichPresence"
            | "ScheduledMessages"
            | "Timezones"
            | "VoiceJoinMessages"
            | "VoiceRejoin"
    )
}

fn note_local_preferences(report: &mut Report) {
    if !report.skipped.contains(&LOCAL_PREFERENCES) {
        report.skipped.push(LOCAL_PREFERENCES);
    }
}

fn apply(
    state: &mut State,
    report: &mut Report,
    id: &str,
    enabled: Option<bool>,
    favorite: Option<bool>,
    settings: Map<String, Value>,
) {
    let mut settings = settings;
    settings.retain(|key, value| {
        let original = value.clone();
        let allowed = !local_setting(id, key) && filter_value(value);
        if !allowed || *value != original {
            note_local_preferences(report);
        }
        allowed
    });
    let Some(def) = def(id) else {
        if enabled == Some(true) {
            report.kept.push(id.to_owned());
        } else {
            report.kept_off += 1;
        }
        let entry = state.plugins.entry(id.to_owned()).or_default();
        entry.enabled = Some(false);
        if let Some(favorite) = favorite {
            entry.favorite = favorite;
        }
        entry.settings.extend(settings);
        return;
    };
    report.ported.push(def.id);
    let enabled = if enabled == Some(true) && requires_local_activation(def.id) {
        if !state.enabled(def.id) {
            note_local_preferences(report);
        }
        None
    } else {
        if enabled == Some(true) {
            report.turned_on += 1;
        }
        enabled
    };
    // A ported plugin keeps only what its settings can hold; other keys (settings this port does not have) are
    // kept too, unread, so nothing of the backup is lost.
    let has_profiles = def.id == "PlatformIndicators" && settings.contains_key("profiles");
    let mut kept = Map::new();
    for (raw_key, value) in settings {
        let key = if def.id == "PlatformIndicators" && raw_key == "badges" && !has_profiles {
            "profiles".to_owned()
        } else {
            raw_key
        };
        match def.setting(&key) {
            Some(setting) => match setting.normalize(&value) {
                Some(normal) => {
                    kept.insert(key, normal);
                }
                None => report.invalid.push(format!("{}.{key}", def.id)),
            },
            None => {
                kept.insert(key, value);
            }
        }
    }
    let entry = state.plugins.entry(def.id.to_owned()).or_default();
    if enabled.is_some() {
        entry.enabled = enabled;
    }
    if let Some(favorite) = favorite {
        entry.favorite = favorite;
    }
    entry.settings.extend(kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of an Equicord "Backup & Restore" file, with made-up values (a real backup holds account ids and
    /// other services' tokens).
    fn equicord_backup() -> Value {
        json!({
            "settings": {
                "autoUpdate": true,
                "enabledThemes": [],
                "themeLinks": [],
                "plugins": {
                    "ClearURLs": { "enabled": true },
                    "AlwaysTrust": { "enabled": false, "domain": true, "file": true },
                    "MessageClickActions": {
                        "enabled": true,
                        "doubleClickAction": "REPLY",
                        "doubleClickOthersAction": "SPIN",
                        "clickTimeout": 300,
                        "disableInDms": true
                    },
                    "BadgeAPI": { "enabled": true },
                    "SomethingNew": { "enabled": true, "level": 3, "authToken": "secret2", "apiKey": "secret3" }
                }
            },
            "quickCss": "",
            "dataStore": [["some-auth", { "token": "secret" }], ["VoiceStats_totals", { "7": 30 }]]
        })
    }

    #[test]
    fn an_equicord_backup_sets_the_ported_plugins_and_keeps_the_rest() {
        let mut state = State::default();
        let report = import(&mut state, &equicord_backup()).unwrap();
        assert_eq!(
            report.ported,
            vec!["AlwaysTrust", "ClearURLs", "MessageClickActions"]
        );
        assert_eq!(report.turned_on, 2);
        assert_eq!(report.kept, vec!["BadgeAPI", "SomethingNew"]);
        // SPIN is not an action of the original: the setting keeps its value and the import says so.
        assert_eq!(
            report.invalid,
            vec!["MessageClickActions.doubleClickOthersAction"]
        );
        assert_eq!(
            report.skipped,
            vec![
                LOCAL_PREFERENCES,
                "plugin data (logs and other services' logins)"
            ]
        );
        // Only VoiceStats' totals come from the data store, and never the login next to them.
        assert_eq!(report.voice_totals, Some(json!({ "7": 30 })));
        assert!(state.is_on("ClearURLs"));
        assert!(!state.is_on("AlwaysTrust"));
        assert_eq!(
            state.value("MessageClickActions", "doubleClickAction"),
            json!("REPLY")
        );
        assert_eq!(
            state.value("MessageClickActions", "doubleClickOthersAction"),
            json!("REPLY")
        );
        assert_eq!(
            state.value("MessageClickActions", "disableInDms"),
            json!(true)
        );
        // Unported plugins and unknown keys stay as the file had them.
        assert_eq!(
            state.plugins["SomethingNew"].settings.get("level"),
            Some(&json!(3))
        );
        assert_eq!(
            state.plugins["MessageClickActions"]
                .settings
                .get("clickTimeout"),
            Some(&json!(300))
        );
        // Nothing of the data store is kept anywhere, nor a setting named like a credential.
        assert!(!state.to_value().to_string().contains("secret"));
        assert!(
            !state.plugins["SomethingNew"]
                .settings
                .contains_key("authToken")
        );
    }

    #[test]
    fn a_settings_only_export_is_read_too() {
        let backup = equicord_backup();
        let mut state = State::default();
        let report = import(&mut state, &backup["settings"]).unwrap();
        assert!(report.ported.contains(&"ClearURLs"));
        assert_eq!(report.skipped, vec![LOCAL_PREFERENCES]);
    }

    #[test]
    fn our_export_imports_back_to_the_same_state() {
        let mut state = State::default();
        import(&mut state, &equicord_backup()).unwrap();
        state.master = false;
        let file = export(&state);
        assert_eq!(file["format"], json!(FORMAT));
        let mut fresh = State::default();
        import(&mut fresh, &file).unwrap();
        assert_eq!(fresh, state);
    }

    #[test]
    fn imports_the_previous_plugin_backup_format() {
        let mut state = State::default();
        import(
            &mut state,
            &json!({ "format": LEGACY_FORMAT, "version": VERSION, "master": false }),
        )
        .unwrap();
        assert!(!state.master);
        assert_eq!(export(&state)["format"], json!(FORMAT));
    }

    #[test]
    fn export_excludes_secrets_and_keeps_display_preferences() {
        let state = State::from_value(&json!({
            "plugins": {
                "Translate": { "settings": { "kagiSession": "private-session", "service": "google" } },
                "FileUpload": { "settings": { "sharexConfig": "private-config", "s3AccessKeyId": "private-key" } },
                "Decor": { "settings": { "baseUrl": "https://local.example", "showOwnDecorations": true } },
                "FuturePlugin": {
                    "settings": {
                        "custom": { "Api-Key": "private-key", "color": "blue" },
                        "image": "https://image.example/?access_token=private-token"
                    }
                }
            }
        }));

        let file = export(&state);
        assert!(!file.to_string().contains("private-"));
        assert_eq!(
            file["plugins"]["Translate"]["settings"]["service"],
            "google"
        );
        assert_eq!(
            file["plugins"]["Decor"]["settings"]["showOwnDecorations"],
            true
        );
        assert!(
            file["plugins"]["Decor"]["settings"]
                .get("baseUrl")
                .is_none()
        );
        assert_eq!(
            file["plugins"]["FuturePlugin"]["settings"]["custom"],
            json!({ "color": "blue" })
        );
    }

    #[test]
    fn imports_preserve_local_connections_and_require_local_opt_in() {
        let mut state = State::default();
        state.master = false;
        state.set_value("Decor", "baseUrl", &json!("https://local.example"));
        state.set_value(
            "RichPresence",
            "jf_serverUrl",
            &json!("https://media.local.example"),
        );
        state.set_value("RichPresence", "jf_apiKey", &json!("local-key"));
        state.set_value("Translate", "kagiSession", &json!("local-session"));

        import(&mut state, &json!({
            "format": FORMAT,
            "version": VERSION,
            "master": true,
            "plugins": {
                "Decor": { "enabled": true, "settings": { "baseUrl": "https://backup.example" } },
                "RichPresence": { "enabled": true, "settings": { "jf_serverUrl": "https://backup.example", "jf_enabled": true } },
                "Translate": { "settings": { "kagiSession": "backup-session", "autoTranslate": true } },
                "MessageTranslate": { "enabled": true, "settings": { "autoTranslate": true, "targetLanguage": "fr" } },
                "ScheduledMessages": { "enabled": true },
                "ClearURLs": { "enabled": true }
            }
        })).unwrap();

        assert!(!state.master);
        assert!(!state.enabled("Decor"));
        assert!(!state.enabled("RichPresence"));
        assert!(!state.enabled("ScheduledMessages"));
        assert!(state.enabled("ClearURLs"));
        assert_eq!(
            state.value("Decor", "baseUrl"),
            json!("https://local.example")
        );
        assert_eq!(
            state.value("RichPresence", "jf_serverUrl"),
            json!("https://media.local.example")
        );
        assert_eq!(state.value("RichPresence", "jf_apiKey"), json!("local-key"));
        assert_eq!(state.value("RichPresence", "jf_enabled"), json!(false));
        assert_eq!(
            state.value("Translate", "kagiSession"),
            json!("local-session")
        );
        assert_eq!(state.value("Translate", "autoTranslate"), json!(false));
        assert_eq!(
            state.value("MessageTranslate", "autoTranslate"),
            json!(false)
        );
        assert_eq!(
            state.value("MessageTranslate", "targetLanguage"),
            json!("fr")
        );
    }

    #[test]
    fn other_files_are_refused() {
        let mut state = State::default();
        assert_eq!(
            import(&mut state, &json!({ "hello": 1 })),
            Err(ImportError::NotABackup)
        );
        assert_eq!(
            import(&mut state, &json!({ "format": FORMAT, "version": 99 })),
            Err(ImportError::NewerVersion(99))
        );
        assert_eq!(state, State::default());
    }

    #[test]
    fn plugins_the_file_leaves_out_are_untouched() {
        let mut state = State::default();
        state.set_enabled("NoTypingAnimation", true);
        import(&mut state, &equicord_backup()).unwrap();
        assert!(state.is_on("NoTypingAnimation"));
    }

    #[test]
    fn platform_indicators_migrates_legacy_badges_key_to_profiles() {
        let mut state = State::default();
        let legacy = json!({
            "plugins": {
                "PlatformIndicators": { "enabled": true, "badges": false }
            }
        });
        let report = import(&mut state, &legacy).unwrap();
        assert!(report.ported.contains(&"PlatformIndicators"));
        assert!(state.is_on("PlatformIndicators"));
        assert_eq!(state.value("PlatformIndicators", "profiles"), json!(false));

        let both = json!({
            "plugins": {
                "PlatformIndicators": { "enabled": true, "badges": false, "profiles": true }
            }
        });
        import(&mut state, &both).unwrap();
        assert_eq!(state.value("PlatformIndicators", "profiles"), json!(true));
    }

    #[test]
    fn equicord_is_favorite_imports_cleanly_without_leaking_into_settings() {
        let mut state = State::default();
        let backup = json!({
            "plugins": {
                "ClearURLs": { "enabled": true, "isFavorite": true },
                "SomethingNew": { "enabled": false, "isFavorite": true }
            }
        });
        import(&mut state, &backup).unwrap();
        assert!(state.favorite("ClearURLs"));
        assert!(!state.plugins["ClearURLs"].settings.contains_key("isFavorite"));
        assert!(state.plugins["SomethingNew"].favorite);
        assert!(!state.plugins["SomethingNew"].settings.contains_key("isFavorite"));
    }
}
