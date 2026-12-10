//! Persists user-defined OpenAI-compatible providers to the global ai48code
//! config (`~/.config/ai48code/ai48code.jsonc`). API keys are never written
//! here; callers store them in `auth.json` instead.

use anyhow::{bail, Context, Result};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const OPENAI_COMPATIBLE_NPM: &str = "@ai-sdk/openai-compatible";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomProviderRequest {
    pub id: String,
    pub name: Option<String>,
    pub base_url: String,
}

/// Provider IDs are config keys and auth.json keys, so keep them simple and
/// stable: lowercase ASCII letters, digits, `-` and `_`, starting alphanumeric.
pub fn validate_provider_id(id: &str) -> Result<()> {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        bail!("Provider ID is required");
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        bail!("Provider ID must start with a lowercase letter or digit");
    }
    if !chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_') {
        bail!("Provider ID may only contain lowercase letters, digits, '-' and '_'");
    }
    if id.len() > 64 {
        bail!("Provider ID must be at most 64 characters");
    }
    Ok(())
}

/// Validates an http(s) base URL and strips trailing slashes so model
/// discovery appends `/models` exactly once.
pub fn normalize_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Base URL is required");
    }
    let url = reqwest::Url::parse(trimmed).context("Base URL is not a valid URL")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        bail!("Base URL must start with http:// or https://");
    }
    Ok(trimmed.trim_end_matches('/').to_string())
}

/// Writes (or updates) `provider.<id>` in the global ai48code config and
/// returns the file path. Existing fields of that provider (such as `models`)
/// are kept; only `name`, `npm`, and `options.baseURL` are set.
pub fn save_custom_provider(
    request: &CustomProviderRequest,
    xdg_config_home: &Path,
) -> Result<PathBuf> {
    validate_provider_id(&request.id)?;
    let base_url = normalize_base_url(&request.base_url)?;

    let path = crate::mcp::add::config_path(
        &crate::mcp::add::global_candidates(xdg_config_home),
        "AI48Code global",
    )?;
    let existing_text = if path.is_file() {
        std::fs::read_to_string(&path)
            .with_context(|| format!("Failed to read config file {}", path.display()))?
    } else {
        String::new()
    };

    let existing_provider = existing_provider_value(&existing_text, &request.id)?;
    let provider = provider_value(existing_provider, request.name.as_deref(), &base_url);

    let updated =
        crate::mcp::add::upsert_section_entry(&existing_text, "provider", &request.id, &provider)
            .with_context(|| format!("Failed to update {}", path.display()))?;
    crate::mcp::add::write_atomic(&path, &updated)?;
    Ok(path)
}

fn existing_provider_value(text: &str, id: &str) -> Result<Option<Map<String, Value>>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let parsed: Value = json5::from_str(text).context("Existing config is not valid JSON/JSONC")?;
    Ok(parsed
        .get("provider")
        .and_then(|providers| providers.get(id))
        .and_then(Value::as_object)
        .cloned())
}

fn provider_value(
    existing: Option<Map<String, Value>>,
    name: Option<&str>,
    base_url: &str,
) -> Value {
    let mut provider = existing.unwrap_or_default();
    if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
        provider.insert("name".to_string(), Value::String(name.to_string()));
    }
    provider.insert(
        "npm".to_string(),
        Value::String(OPENAI_COMPATIBLE_NPM.to_string()),
    );
    let mut options = provider
        .remove("options")
        .and_then(|options| match options {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();
    options.insert("baseURL".to_string(), Value::String(base_url.to_string()));
    provider.insert("options".to_string(), Value::Object(options));
    Value::Object(provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: &str, name: Option<&str>, base_url: &str) -> CustomProviderRequest {
        CustomProviderRequest {
            id: id.to_string(),
            name: name.map(str::to_string),
            base_url: base_url.to_string(),
        }
    }

    #[test]
    fn provider_id_validation() {
        for ok in ["sumopod", "my-gateway", "gw_2", "1router"] {
            assert!(validate_provider_id(ok).is_ok(), "{ok}");
        }
        for bad in ["", "My-Gateway", "-gw", "gw/x", "gw x", "gw.example"] {
            assert!(validate_provider_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn base_url_validation_and_normalization() {
        assert_eq!(
            normalize_base_url("  https://ai.example.com/v1/ ").unwrap(),
            "https://ai.example.com/v1"
        );
        assert_eq!(
            normalize_base_url("http://localhost:8000/v1").unwrap(),
            "http://localhost:8000/v1"
        );
        for bad in ["", "ai.example.com/v1", "ftp://ai.example.com", "https://"] {
            assert!(normalize_base_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn creates_global_config_when_missing() {
        let xdg = tempfile::tempdir().unwrap();
        let path = save_custom_provider(
            &request("my-gw", Some("My Gateway"), "https://gw.example/v1/"),
            xdg.path(),
        )
        .unwrap();

        assert_eq!(path, xdg.path().join("ai48code/ai48code.jsonc"));
        let written: Value = json5::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            written["provider"]["my-gw"],
            serde_json::json!({
                "name": "My Gateway",
                "npm": OPENAI_COMPATIBLE_NPM,
                "options": { "baseURL": "https://gw.example/v1" }
            })
        );
    }

    #[test]
    fn adds_provider_and_preserves_comments_and_other_keys() {
        let xdg = tempfile::tempdir().unwrap();
        let path = xdg.path().join("ai48code/ai48code.jsonc");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{
  // keep me
  "disabled_providers": ["old"],
  "provider": {
    "existing": {
      "npm": "@ai-sdk/openai-compatible",
      "options": { "baseURL": "https://existing/v1" }, // trailing note
    },
  },
}
"#,
        )
        .unwrap();

        save_custom_provider(&request("fresh", None, "https://fresh/v1"), xdg.path()).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("// keep me"));
        assert!(text.contains("// trailing note"));
        let written: Value = json5::from_str(&text).unwrap();
        assert_eq!(written["disabled_providers"], serde_json::json!(["old"]));
        assert_eq!(
            written["provider"]["existing"]["options"]["baseURL"],
            "https://existing/v1"
        );
        assert_eq!(
            written["provider"]["fresh"]["options"]["baseURL"],
            "https://fresh/v1"
        );
        assert!(written["provider"]["fresh"].get("name").is_none());
    }

    #[test]
    fn updating_existing_provider_keeps_its_models_and_options() {
        let xdg = tempfile::tempdir().unwrap();
        let path = xdg.path().join("ai48code/ai48code.jsonc");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{ "provider": { "gw": {
                "name": "Old",
                "options": { "baseURL": "https://old/v1", "timeout": 1000 },
                "models": { "m1": { "name": "M1" } }
            } } }"#,
        )
        .unwrap();

        save_custom_provider(&request("gw", Some("New"), "https://new/v1"), xdg.path()).unwrap();

        let written: Value = json5::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let gw = &written["provider"]["gw"];
        assert_eq!(gw["name"], "New");
        assert_eq!(gw["npm"], OPENAI_COMPATIBLE_NPM);
        assert_eq!(gw["options"]["baseURL"], "https://new/v1");
        assert_eq!(gw["options"]["timeout"], 1000);
        assert_eq!(gw["models"]["m1"]["name"], "M1");
    }

    #[test]
    fn written_provider_is_loaded_as_openai_compatible() {
        let xdg = tempfile::tempdir().unwrap();
        let path =
            save_custom_provider(&request("gw", Some("GW"), "https://gw/v1"), xdg.path()).unwrap();

        let raw: Value = json5::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut diagnostics = crate::config::configuration::ConfigDiagnostics::default();
        let config = crate::config::configuration::parse_merged_config(&raw, &mut diagnostics);
        let gw = config.custom_providers.get("gw").expect("provider loaded");
        assert_eq!(gw.base_url.as_deref(), Some("https://gw/v1"));
        assert_eq!(gw.npm.as_deref(), Some(OPENAI_COMPATIBLE_NPM));
        assert!(gw.api_key.is_none());
    }
}
