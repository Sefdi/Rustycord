//! Which plugins are on and what their settings hold.

use super::registry::{DEFS, def};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dc_auth::credentials::{CredentialError, Store};
use dc_proto::secrets::Token;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

const LOCAL_SECRETS: &[(&str, &str)] = &[
    ("InvisibleChat", "savedPasswords"),
    ("MusicRichPresence", "apiKey"),
    ("RichPresence", "abs_password"),
    ("RichPresence", "jf_apiKey"),
    ("RichPresence", "nd_password"),
    ("RichPresence", "px_token"),
    ("Translate", "deeplApiKey"),
    ("Translate", "kagiSession"),
];

fn credential_entry(id: &str, key: &str) -> String {
    format!("plugin-setting:{id}:{key}")
}

fn save_credential(store: &Store, entry: &str, secret: &str) -> Result<(), CredentialError> {
    store.save(entry, &Token::new(URL_SAFE_NO_PAD.encode(secret)))
}

fn load_credential(store: &Store, entry: &str) -> Result<Option<String>, CredentialError> {
    store
        .load(entry)?
        .map(|token| {
            let bytes = URL_SAFE_NO_PAD
                .decode(token.expose())
                .map_err(|_| CredentialError::Invalid)?;
            String::from_utf8(bytes).map_err(|_| CredentialError::Invalid)
        })
        .transpose()
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    /// The master switch: off, every plugin is off whatever its own switch says.
    pub master: bool,
    /// By plugin id. Plugins that are not ported yet keep what an import gave them, so a later port starts from
    /// the imported settings.
    pub plugins: BTreeMap<String, Entry>,
    vault_fields: BTreeSet<(&'static str, &'static str)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Entry {
    /// `None` until the switch is used or imported: the definition's default applies.
    pub enabled: Option<bool>,
    /// Whether the user starred this plugin as a favorite.
    pub favorite: bool,
    /// As stored, valid or not; [`State::value`] checks a value against its setting when read.
    pub settings: Map<String, Value>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            // On, so the plugins that default to on (MessageClickActions) work out of the box; every other plugin
            // is off until its own switch is used.
            master: true,
            plugins: BTreeMap::new(),
            vault_fields: BTreeSet::new(),
        }
    }
}

impl State {
    /// The plugin's own switch, ignoring the master switch.
    pub(crate) fn enabled(&self, id: &str) -> bool {
        let Some(def) = def(id) else {
            return false;
        };
        self.plugins
            .get(id)
            .and_then(|entry| entry.enabled)
            .unwrap_or(def.default_on)
    }

    /// The plugin may act now: it is turned on and so is the master switch. Every yes is counted as an effect
    /// ([`super::note`]), so a run with the plugins off can prove that none of them acted.
    pub(crate) fn is_on(&self, id: &str) -> bool {
        let on = self.master && self.enabled(id);
        if on {
            super::note(id);
        }
        on
    }

    pub(crate) fn set_enabled(&mut self, id: &str, on: bool) {
        self.plugins.entry(id.to_owned()).or_default().enabled = Some(on);
    }

    /// Whether the plugin is starred as a favorite.
    pub(crate) fn favorite(&self, id: &str) -> bool {
        if def(id).is_none() {
            return false;
        }
        self.plugins.get(id).is_some_and(|entry| entry.favorite)
    }

    pub(crate) fn set_favorite(&mut self, id: &str, on: bool) {
        self.plugins.entry(id.to_owned()).or_default().favorite = on;
    }

    /// The setting's stored value if it is valid for the setting, else its default; `Null` for an unknown setting.
    pub(crate) fn value(&self, id: &str, key: &str) -> Value {
        let Some(setting) = def(id).and_then(|def| def.setting(key)) else {
            return Value::Null;
        };
        self.plugins
            .get(id)
            .and_then(|entry| entry.settings.get(key))
            .and_then(|stored| setting.normalize(stored))
            .unwrap_or_else(|| setting.default_value())
    }

    /// Stores a setting, normalized. Returns false and changes nothing when the value cannot be the setting's.
    pub(crate) fn set_value(&mut self, id: &str, key: &str, value: &Value) -> bool {
        let Some(normal) = def(id)
            .and_then(|def| def.setting(key))
            .and_then(|setting| setting.normalize(value))
        else {
            return false;
        };
        self.plugins
            .entry(id.to_owned())
            .or_default()
            .settings
            .insert(key.to_owned(), normal);
        true
    }

    /// Ported plugins that are on (own switch), counting the default ones.
    pub(crate) fn enabled_count(&self) -> usize {
        DEFS.iter().filter(|def| self.enabled(def.id)).count()
    }

    pub(crate) fn from_value(value: &Value) -> Self {
        let master = value.get("master").and_then(Value::as_bool).unwrap_or(true);
        let plugins = value
            .get("plugins")
            .and_then(Value::as_object)
            .map(|plugins| {
                plugins
                    .iter()
                    .map(|(id, entry)| {
                        let entry = Entry {
                            enabled: entry.get("enabled").and_then(Value::as_bool),
                            favorite: entry
                                .get("favorite")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            settings: entry
                                .get("settings")
                                .and_then(Value::as_object)
                                .cloned()
                                .unwrap_or_default(),
                        };
                        (id.clone(), entry)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            master,
            plugins,
            vault_fields: BTreeSet::new(),
        }
    }

    pub(super) fn restore_credentials(&mut self) -> bool {
        let store = Store::app();
        let mut rewrite = false;
        for &(id, key) in LOCAL_SECRETS {
            let Some(value) = self
                .plugins
                .get_mut(id)
                .and_then(|entry| entry.settings.get_mut(key))
            else {
                continue;
            };
            let entry = credential_entry(id, key);
            if value.as_bool() == Some(true) {
                self.vault_fields.insert((id, key));
                match load_credential(&store, &entry) {
                    Ok(Some(secret)) => *value = Value::String(secret),
                    Ok(None) => {
                        tracing::warn!(plugin = id, setting = key, "Plugin credential is missing")
                    }
                    Err(error) => tracing::warn!(
                        plugin = id,
                        setting = key,
                        ?error,
                        "Plugin credential could not be read"
                    ),
                }
            } else if let Some(secret) = value.as_str().filter(|secret| !secret.is_empty()) {
                match save_credential(&store, &entry, secret) {
                    Ok(()) => {
                        self.vault_fields.insert((id, key));
                        rewrite = true;
                    }
                    Err(error) => tracing::warn!(
                        plugin = id,
                        setting = key,
                        ?error,
                        "Plugin credential migration could not be completed"
                    ),
                }
            }
        }
        if let Some(entry) = self.plugins.get_mut("RichPresence")
            && entry.settings.remove("nd_lastfmApiKey").is_some()
        {
            rewrite = true;
        }
        rewrite
    }

    pub(super) fn persist_credential_changes(&mut self, previous: &Self) {
        let store = Store::app();
        for &(id, key) in LOCAL_SECRETS {
            let before = previous
                .plugins
                .get(id)
                .and_then(|entry| entry.settings.get(key));
            let after = self
                .plugins
                .get(id)
                .and_then(|entry| entry.settings.get(key));
            if before == after {
                continue;
            }
            let entry_name = credential_entry(id, key);
            let secret = after
                .and_then(Value::as_str)
                .filter(|secret| !secret.is_empty());
            let previously_stored = self.vault_fields.contains(&(id, key));
            let result = match secret {
                Some(secret) => save_credential(&store, &entry_name, secret),
                None if previously_stored => store.forget(&entry_name),
                None => Ok(()),
            };
            match result {
                Ok(()) if secret.is_some() => {
                    self.vault_fields.insert((id, key));
                }
                Ok(()) => {
                    self.vault_fields.remove(&(id, key));
                }
                Err(error) => {
                    tracing::warn!(
                        plugin = id,
                        setting = key,
                        ?error,
                        "Plugin credential change could not be saved"
                    );
                    let settings = &mut self.plugins.entry(id.to_owned()).or_default().settings;
                    if let Some(previous) = before {
                        settings.insert(key.to_owned(), previous.clone());
                    } else {
                        settings.remove(key);
                    }
                }
            }
        }
    }

    pub(crate) fn to_value(&self) -> Value {
        self.serialized(false)
    }

    pub(super) fn persisted_value(&self) -> Value {
        self.serialized(true)
    }

    fn serialized(&self, use_vault_markers: bool) -> Value {
        let plugins: Map<String, Value> = self
            .plugins
            .iter()
            .map(|(id, entry)| {
                let mut object = Map::new();
                if let Some(enabled) = entry.enabled {
                    object.insert("enabled".to_owned(), Value::Bool(enabled));
                }
                if entry.favorite {
                    object.insert("favorite".to_owned(), Value::Bool(true));
                }
                if !entry.settings.is_empty() {
                    let settings = entry
                        .settings
                        .iter()
                        .map(|(key, value)| {
                            let marked = use_vault_markers
                                && self
                                    .vault_fields
                                    .iter()
                                    .any(|&(plugin, setting)| plugin == id && setting == key);
                            let stored = if marked {
                                Value::Bool(true)
                            } else {
                                value.clone()
                            };
                            (key.clone(), stored)
                        })
                        .collect();
                    object.insert("settings".to_owned(), Value::Object(settings));
                }
                (id.clone(), Value::Object(object))
            })
            .collect();
        json!({ "master": self.master, "plugins": plugins })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_are_off_until_turned_on_except_their_defaults() {
        let mut state = State::default();
        assert!(!state.is_on("ClearURLs"));
        assert!(state.is_on("MessageClickActions"));
        state.set_enabled("ClearURLs", true);
        assert!(state.is_on("ClearURLs"));
        state.master = false;
        assert!(!state.is_on("ClearURLs"));
        assert!(!state.is_on("MessageClickActions"));
        assert!(
            state.enabled("ClearURLs"),
            "the plugin's own switch is kept"
        );
        assert!(!state.is_on("NoSuchPlugin"));
    }

    #[test]
    fn values_fall_back_to_the_default_when_missing_or_invalid() {
        let mut state = State::default();
        let id = "MessageClickActions";
        assert_eq!(state.value(id, "doubleClickAction"), json!("EDIT"));
        assert!(!state.set_value(id, "doubleClickAction", &json!("SPIN")));
        assert!(state.set_value(id, "doubleClickAction", &json!("REPLY")));
        assert_eq!(state.value(id, "doubleClickAction"), json!("REPLY"));
        state
            .plugins
            .get_mut(id)
            .unwrap()
            .settings
            .insert("disableInDms".to_owned(), json!("yes"));
        assert_eq!(state.value(id, "disableInDms"), json!(false));
        assert_eq!(state.value(id, "noSuchSetting"), Value::Null);
    }

    #[test]
    fn persisted_settings_use_markers_for_vault_credentials() {
        let mut state = State::default();
        state.set_value("Translate", "kagiSession", &json!("stored-session"));
        state.set_value("Translate", "autoTranslate", &json!(false));
        state.vault_fields.insert(("Translate", "kagiSession"));

        assert_eq!(state.value("Translate", "kagiSession"), "stored-session");
        assert_eq!(
            state.persisted_value()["plugins"]["Translate"]["settings"],
            json!({ "kagiSession": true, "autoTranslate": false })
        );
    }

    #[test]
    fn the_state_survives_a_round_trip_through_json() {
        let mut state = State {
            master: false,
            ..State::default()
        };
        state.set_enabled("ClearURLs", true);
        state.set_value("MessageClickActions", "disableInDms", &json!(true));
        state.plugins.insert(
            "NotPortedYet".to_owned(),
            Entry {
                enabled: Some(true),
                favorite: false,
                settings: json!({ "anything": [1, 2] }).as_object().unwrap().clone(),
            },
        );
        let back = State::from_value(&state.to_value());
        assert_eq!(back, state);
        assert_eq!(State::from_value(&Value::Null), State::default());
    }

    #[test]
    fn show_hidden_channels_is_removed_and_stale_saved_entry_stays_harmless() {
        assert!(!crate::plugins::registry_has("ShowHiddenChannels"));
        let loaded = State::from_value(&json!({
            "master": true,
            "plugins": {
                "ShowHiddenChannels": {
                    "enabled": true,
                    "settings": {"channelStyle": 1, "showMode": 1}
                }
            }
        }));
        assert!(!loaded.enabled("ShowHiddenChannels"));
        assert!(!loaded.is_on("ShowHiddenChannels"));
        assert_eq!(
            loaded.value("ShowHiddenChannels", "showMode"),
            Value::Null
        );
    }

    #[test]
    fn favorites_round_trip_through_json() {
        let mut state = State::default();
        assert!(!state.favorite("ClearURLs"));
        assert!(!state.favorite("NoSuchPlugin"));
        state.set_favorite("ClearURLs", true);
        assert!(state.favorite("ClearURLs"));
        let serialized = state.to_value();
        assert_eq!(serialized["plugins"]["ClearURLs"]["favorite"], json!(true));
        let reloaded = State::from_value(&serialized);
        assert!(reloaded.favorite("ClearURLs"));
        let mut plain = State::default();
        plain.set_enabled("ClearURLs", true);
        assert!(plain.to_value()["plugins"]["ClearURLs"].get("favorite").is_none());
    }
}
