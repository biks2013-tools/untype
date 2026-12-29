//! The model providers the assistant can use and what of the environment each
//! needs, in the names untype has always used. The models themselves, and how
//! each is asked, are in the catalogue of Agent-RustLib.

use std::collections::HashMap;

use agent_rustlib::catalog::{self, Profile};
use agent_rustlib::llm::ModelSettings;
use serde_json::{Value, json};
use url::Url;

/// Waiting for the first or the next bytes. Models that think can be silent
/// for minutes.
const SILENCE_SECONDS: u64 = 600;
/// After a failure that passes: tries again after 2, 4 and 8 seconds.
const RETRIES: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    AzureAnthropic,
    Azure,
    Google,
    OpenAI,
}

/// Reads a variable of the environment.
pub type Environment<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Where a provider is and the key it takes.
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// `None` for a provider that has one public address.
    pub base_url: Option<String>,
    pub api_key: String,
}

impl std::fmt::Debug for Endpoint {
    /// Without the key.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Endpoint").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

impl Provider {
    pub const ALL: [Self; 5] = [Self::Anthropic, Self::Azure, Self::Google, Self::OpenAI, Self::AzureAnthropic];

    /// The value of `UNTYPE_AGENT_LLM_PROVIDER`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::AzureAnthropic => "azure-anthropic",
            Self::Azure => "azure",
            Self::Google => "google",
            Self::OpenAI => "openai",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::AzureAnthropic => "Claude on Azure Foundry",
            Self::Azure => "Azure",
            Self::Google => "Google",
            Self::OpenAI => "OpenAI",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.id() == id)
    }

    /// Its name in Agent-RustLib.
    pub const fn library_id(self) -> &'static str {
        match self {
            Self::Azure => "azure-openai",
            Self::Google => "gemini",
            _ => self.id(),
        }
    }

    pub fn models(self) -> &'static [Profile] {
        catalog::models(self.library_id())
    }

    pub fn model(self, id: &str) -> Option<&'static Profile> {
        catalog::find(self.library_id(), id)
    }

    /// The provider's API key, `None` when it is not set.
    pub fn api_key(self, environment: Environment) -> Option<String> {
        let names: &[&str] = match self {
            Self::Anthropic => &["ANTHROPIC_API_KEY"],
            Self::AzureAnthropic => &["ANTHROPIC_FOUNDRY_API_KEY"],
            Self::Azure => &["AZURE_OPENAI_API_KEY"],
            // Two names of the same key; untype itself keeps the second.
            Self::Google => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            Self::OpenAI => &["OPENAI_API_KEY"],
        };
        names.iter().find_map(|name| setting(environment, name))
    }

    /// Where the provider is. An error when its settings are missing or
    /// contradict each other.
    pub fn endpoint(self, environment: Environment) -> Result<Endpoint, String> {
        let api_key = self.api_key(environment).ok_or_else(|| {
            format!("there is no API key for the assistant's provider \"{}\" (Settings → API keys)", self.id())
        })?;
        let base_url = match self {
            Self::AzureAnthropic => Some(foundry_base_url(environment)?),
            Self::Azure => Some(azure_base_url(environment)?),
            Self::Anthropic | Self::Google | Self::OpenAI => None,
        };
        Ok(Endpoint { base_url, api_key })
    }

    /// The name the provider knows the model by: on Azure the deployment's,
    /// which is the model's id unless `AZURE_OPENAI_DEPLOYMENT_NAME_MAP`
    /// (`model=deployment,…`) says otherwise.
    pub fn deployment(self, model: &Profile, environment: Environment) -> String {
        let map = (self == Self::Azure).then(|| setting(environment, "AZURE_OPENAI_DEPLOYMENT_NAME_MAP")).flatten();
        map.iter()
            .flat_map(|map| map.split(','))
            .filter_map(|entry| entry.split_once('='))
            .find(|(id, name)| id.trim() == model.id && !name.trim().is_empty())
            .map_or_else(|| model.id.clone(), |(_, name)| name.trim().to_string())
    }

    /// What Agent-RustLib needs to ask a model as its catalogue says.
    pub fn settings(self, model: &Profile, environment: Environment) -> Result<ModelSettings, String> {
        let Endpoint { base_url, api_key } = self.endpoint(environment)?;
        let address = base_url.unwrap_or_default();
        let vars = match self {
            Self::Anthropic => vec![("ANTHROPIC_API_KEY", api_key)],
            Self::AzureAnthropic => vec![("AZURE_AI_INFERENCE_KEY", api_key), ("AZURE_AI_INFERENCE_ENDPOINT", address)],
            Self::Azure => vec![
                ("AZURE_OPENAI_API_KEY", api_key),
                ("AZURE_OPENAI_ENDPOINT", address.clone()),
                // The address as it is, also when it is not a resource's own.
                ("AZURE_OPENAI_BASE_URL", address),
                ("AZURE_OPENAI_DEPLOYMENT", self.deployment(model, environment)),
            ],
            Self::Google => vec![("GOOGLE_API_KEY", api_key)],
            Self::OpenAI => vec![("OPENAI_API_KEY", api_key)],
        };
        Ok(ModelSettings {
            provider: self.library_id().to_string(),
            model: model.id.clone(),
            // The catalogue's own goes before it.
            thinking: "off".to_string(),
            as_in_catalog: true,
            max_output_tokens: model.max_tokens,
            context_window: model.context,
            timeout_secs: SILENCE_SECONDS,
            max_retries: RETRIES,
            prices: None,
            vars: vars.into_iter().map(|(name, value)| (name.to_string(), value)).collect::<HashMap<_, _>>(),
        })
    }
}

fn setting(environment: Environment, name: &str) -> Option<String> {
    environment(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

fn without_trailing_slashes(url: &Url) -> String {
    url.as_str().trim_end_matches('/').to_string()
}

/// `ANTHROPIC_FOUNDRY_RESOURCE` (the resource's name) or
/// `ANTHROPIC_FOUNDRY_BASE_URL` (the whole address), only one of the two.
fn foundry_base_url(environment: Environment) -> Result<String, String> {
    let base_url = setting(environment, "ANTHROPIC_FOUNDRY_BASE_URL");
    let raw = match (base_url, setting(environment, "ANTHROPIC_FOUNDRY_RESOURCE")) {
        (Some(_), Some(_)) => {
            return Err("Set only one of ANTHROPIC_FOUNDRY_RESOURCE and ANTHROPIC_FOUNDRY_BASE_URL.".to_string());
        }
        (None, None) => {
            let message = "Claude on Azure Foundry needs ANTHROPIC_FOUNDRY_RESOURCE (or ANTHROPIC_FOUNDRY_BASE_URL).";
            return Err(message.to_string());
        }
        (Some(base_url), None) => base_url,
        (None, Some(resource)) => format!("https://{resource}.services.ai.azure.com/anthropic"),
    };
    let mut url = Url::parse(&raw).map_err(|_| format!("ANTHROPIC_FOUNDRY_BASE_URL is not an address: {raw}"))?;
    // An address copied with the endpoint's path is cut back to …/anthropic.
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix("/v1/messages").or_else(|| path.strip_suffix("/v1")).unwrap_or(path).to_string();
    url.set_path(&path);
    url.set_query(None);
    Ok(without_trailing_slashes(&url))
}

/// `AZURE_OPENAI_BASE_URL`, or the address of `AZURE_OPENAI_RESOURCE_NAME`.
fn azure_base_url(environment: Environment) -> Result<String, String> {
    let raw = match (setting(environment, "AZURE_OPENAI_BASE_URL"), setting(environment, "AZURE_OPENAI_RESOURCE_NAME")) {
        (Some(base_url), _) => base_url,
        (None, Some(resource)) => format!("https://{resource}.openai.azure.com/openai/v1"),
        (None, None) => {
            return Err("Azure OpenAI needs AZURE_OPENAI_BASE_URL or AZURE_OPENAI_RESOURCE_NAME.".to_string());
        }
    };
    let mut url = Url::parse(&raw).map_err(|_| format!("AZURE_OPENAI_BASE_URL is not an address: {raw}"))?;
    let host = url.host_str().unwrap_or_default();
    let is_azure =
        [".openai.azure.com", ".cognitiveservices.azure.com", ".ai.azure.com"].iter().any(|end| host.ends_with(end));
    if is_azure && matches!(url.path().trim_end_matches('/'), "" | "/openai" | "/openai/v1/responses") {
        url.set_path("/openai/v1");
        url.set_query(None);
    }
    Ok(without_trailing_slashes(&url))
}

/// The providers and their models, as untype's settings read them.
pub fn listing(environment: Environment) -> Value {
    let providers: Vec<Value> = Provider::ALL
        .into_iter()
        .map(|provider| {
            let models = provider.models().iter().map(|model| json!({"id": model.id, "name": model.name}));
            // For Azure the key counts, as before; its address is asked for when it runs.
            let is_configured = match provider {
                Provider::Azure => provider.api_key(environment).is_some(),
                _ => provider.endpoint(environment).is_ok(),
            };
            json!({
                "id": provider.id(),
                "name": provider.name(),
                "configured": is_configured,
                "models": models.collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"providers": providers})
}
