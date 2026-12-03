use std::collections::{BTreeMap, BTreeSet};

use crate::errors::{LiteGifError, Result};
use crate::models::Language;

const PT_BR_JSON: &str = include_str!("../locales/pt-BR.json");
const EN_JSON: &str = include_str!("../locales/en.json");

#[derive(Debug, Clone)]
pub struct I18nCatalog {
    pt_br: BTreeMap<String, String>,
    en: BTreeMap<String, String>,
    active: Language,
}

impl I18nCatalog {
    pub fn embedded(active: Language) -> Result<Self> {
        let pt_br: BTreeMap<String, String> = serde_json::from_str(PT_BR_JSON)
            .map_err(|err| LiteGifError::new("error.i18n.load", err.to_string()))?;
        let en: BTreeMap<String, String> = serde_json::from_str(EN_JSON)
            .map_err(|err| LiteGifError::new("error.i18n.load", err.to_string()))?;
        let catalog = Self { pt_br, en, active };
        catalog.validate_parity()?;
        Ok(catalog)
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

    pub fn validate_parity(&self) -> Result<()> {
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

fn extract_placeholders(template: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('}') else {
            break;
        };
        let token = &after_start[..end];
        if !token.is_empty() {
            found.insert(token.to_owned());
        }
        rest = &after_start[end + 1..];
    }
    found
}
