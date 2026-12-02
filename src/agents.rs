use std::collections::{hash_map::Entry, HashMap};

use serde::Deserialize;

use crate::laravel::LaravelAgents;

pub(crate) type AgentLookup = Result<Option<AgentConfig>, (axum::http::StatusCode, &'static str)>;

#[derive(Clone)]
pub struct AgentConfig {
    pub model: String,
    pub instructions: Option<String>,
}

pub struct AgentCatalog {
    default: AgentConfig,
    agents: HashMap<String, AgentConfig>,
    laravel: Option<LaravelAgents>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AgentDefinition {
    pub(crate) id: String,
    pub(crate) model: String,
    pub(crate) instructions: String,
}

impl AgentCatalog {
    pub fn new(default_model: String, json: Option<&str>) -> Result<Self, String> {
        if !valid_model(&default_model) {
            return Err("GEMINI_MODEL debe ser un identificador de modelo válido".into());
        }

        let definitions: Vec<AgentDefinition> = match json {
            Some(json) => serde_json::from_str(json)
                .map_err(|error| format!("Catálogo de agentes inválido: {error}"))?,
            None => Vec::new(),
        };
        let mut agents = HashMap::new();
        for definition in definitions {
            if !definition.is_valid() {
                return Err(
                    "Cada agente requiere un ID, un modelo y sus instrucciones válidas".into(),
                );
            }

            match agents.entry(definition.id) {
                Entry::Vacant(entry) => {
                    entry.insert(AgentConfig {
                        model: definition.model,
                        instructions: Some(definition.instructions),
                    });
                }
                Entry::Occupied(_) => {
                    return Err("El catálogo contiene un ID de agente duplicado".into())
                }
            }
        }

        Ok(Self {
            default: AgentConfig {
                model: default_model,
                instructions: None,
            },
            agents,
            laravel: None,
        })
    }

    pub fn from_laravel(default_model: String, url: &str, token: String) -> Result<Self, String> {
        let mut catalog = Self::new(default_model, None)?;
        catalog.laravel = Some(LaravelAgents::new(url, token)?);
        Ok(catalog)
    }

    pub(crate) async fn resolve(&self, id: Option<&str>) -> AgentLookup {
        let Some(id) = id else {
            return Ok(Some(self.default.clone()));
        };

        if !valid_id(id) {
            return Ok(None);
        }
        match &self.laravel {
            Some(laravel) => laravel.resolve(id).await,
            None => Ok(self.agents.get(id).cloned()),
        }
    }
}

impl AgentDefinition {
    pub(crate) fn is_valid(&self) -> bool {
        valid_id(&self.id) && valid_model(&self.model) && !self.instructions.trim().is_empty()
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        && model != "."
        && model != ".."
}
