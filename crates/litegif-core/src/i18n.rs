use std::collections::{BTreeMap, BTreeSet};

use crate::errors::{LiteGifError, Result};
use crate::models::Language;

const PT_BR_JSON: &str = include_str!("../locales/pt-BR.json");
const EN_JSON: &str = include_str!("../locales/en.json");

pub type I18nService = I18nCatalog;

#[derive(Debug, Clone)]
pub struct I18nCatalog {
    pt_br: BTreeMap<String, String>,
    en: BTreeMap<String, String>,
    active: Language,
}

impl I18nCatalog {
    pub fn embedded(active: Language) -> Result<Self> {
        Self::from_json_strs(PT_BR_JSON, EN_JSON, active)
    }

    pub fn from_json_strs(pt_br_json: &str, en_json: &str, active: Language) -> Result<Self> {
        let pt_br: BTreeMap<String, String> = serde_json::from_str(pt_br_json)
            .map_err(|err| LiteGifError::new("error.i18n.load", err.to_string()))?;
        let en: BTreeMap<String, String> = serde_json::from_str(en_json)
            .map_err(|err| LiteGifError::new("error.i18n.load", err.to_string()))?;
        let catalog = Self { pt_br, en, active };
        catalog.validate_parity()?;
        Ok(catalog)
    }

    pub fn detect_language(locale_tag: &str) -> Language {
        Language::from_locale_tag(locale_tag)
    }

    pub fn language(&self) -> Language {
        self.active
    }

    pub fn set_language(&mut self, language: Language) {
        self.active = language;
    }

    pub fn key_count(&self) -> usize {
        self.en.len()
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.en.contains_key(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.en.keys().map(String::as_str)
    }

    /// Looks up a translation key in the active language, falling back to English or the key itself.
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        let map = match self.active {
            Language::PtBr => &self.pt_br,
            Language::En => &self.en,
        };
        map.get(key)
            .or_else(|| self.en.get(key))
            .map(String::as_str)
            .unwrap_or(key)
    }

    /// Formats a translation key replacing `{param}` placeholders in a single safe pass.
    pub fn tf(&self, key: &str, params: &[(&str, &str)]) -> String {
        format_placeholders(self.t(key), params)
    }

    pub fn placeholders_for(&self, key: &str) -> BTreeSet<String> {
        self.en
            .get(key)
            .map(|tpl| extract_placeholders(tpl))
            .unwrap_or_default()
    }

    pub fn validate_parity(&self) -> Result<()> {
        for key in self.pt_br.keys() {
            if !self.en.contains_key(key) {
                return Err(LiteGifError::new(
                    "error.i18n.parity",
                    format!("missing key in en: {key}"),
                ));
            }
        }

        if self.pt_br.len() != self.en.len() {
            return Err(LiteGifError::new(
                "error.i18n.parity",
                format!(
                    "key count mismatch: pt-BR={} vs en={}",
                    self.pt_br.len(),
                    self.en.len()
                ),
            ));
        }

        for (key, en_val) in &self.en {
            let Some(pt_val) = self.pt_br.get(key) else {
                return Err(LiteGifError::new(
                    "error.i18n.parity",
                    format!("missing key in pt-BR: {key}"),
                ));
            };
            if en_val.trim().is_empty() || pt_val.trim().is_empty() {
                return Err(LiteGifError::new(
                    "error.i18n.parity",
                    format!("empty translation value for key: {key}"),
                ));
            }
            if extract_placeholders(en_val) != extract_placeholders(pt_val) {
                return Err(LiteGifError::new(
                    "error.i18n.parity",
                    format!("placeholder mismatch for key: {key}"),
                ));
            }
        }
        Ok(())
    }
}

fn format_placeholders(template: &str, params: &[(&str, &str)]) -> String {
    if params.is_empty() || !template.contains('{') {
        return template.to_owned();
    }

    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;

    while let Some(open_idx) = rest.find('{') {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 1..];
        let Some(close_idx) = after_open.find('}') else {
            out.push('{');
            out.push_str(after_open);
            return out;
        };

        let token = &after_open[..close_idx];
        if !token.is_empty() && !token.contains('{') {
            if let Some((_, value)) = params.iter().rev().find(|(k, _)| *k == token) {
                out.push_str(value);
            } else {
                out.push('{');
                out.push_str(token);
                out.push('}');
            }
            rest = &after_open[close_idx + 1..];
        } else {
            out.push('{');
            rest = after_open;
        }
    }

    out.push_str(rest);
    out
}

pub fn extract_placeholders(template: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('}') else {
            break;
        };
        let token = &after_start[..end];
        if !token.is_empty() && !token.contains('{') {
            found.insert(token.to_owned());
        }
        rest = &after_start[end + 1..];
    }
    found
}
