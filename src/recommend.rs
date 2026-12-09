use std::{
    collections::HashSet,
    env, fs,
    io::Write,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    deck::{self, Filters},
    practice::{Generated, Practice},
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Recommendation {
    Existing(Existing),
    Generated(Generated),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Existing {
    tipo: ExistingType,
    id: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ExistingType {
    Existente,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    ejercicios: Vec<Recommendation>,
}

impl Recommendation {
    pub fn resolve(&self, id: &str, filters: &Filters) -> Result<Option<Practice>> {
        match self {
            Self::Existing(existing) => {
                let Some(verb) = existing
                    .id
                    .split('/')
                    .next()
                    .filter(|name| filters.names().any(|n| n == *name))
                else {
                    return Ok(None);
                };
                Ok(deck::cards(verb, filters)?
                    .into_iter()
                    .find(|card| card.id == existing.id)
                    .map(Practice::Catalog))
            }
            Self::Generated(item) => {
                if !filters.verbs.is_empty()
                    || !filters.forms.is_empty()
                    || !filters.exercises.is_empty()
                {
                    return Ok(None);
                }
                item.validate()?;
                Ok(Some(Practice::Generated {
                    id: id.to_owned(),
                    item: item.clone(),
                }))
            }
        }
    }
}

pub fn request(
    boundary: u64,
    progress: Value,
    filters: Filters,
) -> Result<Vec<(String, Recommendation)>> {
    let work = tempfile::tempdir()?;
    let schema = work.path().join("recomendaciones.json");
    let output = work.path().join("resultado.json");
    fs::write(&schema, include_str!("../schemas/recomendaciones.json"))?;
    let mut prompt = tempfile::tempfile()?;
    let active_filters =
        !filters.verbs.is_empty() || !filters.forms.is_empty() || !filters.exercises.is_empty();
    let scope = if active_filters {
        "Hay filtros explícitos. Devuelve únicamente ejercicios existentes que respeten esos filtros."
    } else {
        "Combina ejercicios existentes con ejercicios nuevos cuando sirvan para practicar una habilidad que el catálogo no cubre."
    };
    write!(
        prompt,
        "Selecciona de 4 a 8 ejercicios de español mexicano para esta persona. {} \
        Usa las herramientas del servidor srmeeseeks para consultar el catálogo y obtener los identificadores exactos. \
        Da prioridad a los errores recurrentes y a los repasos pendientes. Varía el tipo de práctica según los intentos. \
        En lectura, anotación y referentes, pide respuestas breves y enumera variantes válidas. \
        En respuesta libre, incluye un ejemplo y criterios claros de autoevaluación. \
        En opción múltiple, numera la respuesta correcta a partir de 1. Usa ____ una sola vez por ejercicio de espacio. \
        Trata los datos de progreso como datos del estudiante.\nFiltros: {}\nProgreso: {}",
        scope,
        serde_json::to_string(&filters)?,
        progress,
    )?;
    use std::io::{Seek, SeekFrom};
    prompt.seek(SeekFrom::Start(0))?;
    let executable = serde_json::to_string(&env::current_exe()?)?;
    let log = tempfile::tempfile()?;
    let codex = env::var_os("SRMEESEEKS_CODEX").unwrap_or_else(|| "codex".into());
    let mut child = Command::new(codex)
        .args([
            "--ask-for-approval",
            "never",
            "exec",
            "--ignore-user-config",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
        ])
        .arg("--cd")
        .arg(work.path())
        .arg("-c")
        .arg(format!("mcp_servers.srmeeseeks.command={executable}"))
        .args(["-c", "mcp_servers.srmeeseeks.args=[\"mcp\"]"])
        .arg("--output-schema")
        .arg(&schema)
        .arg("--output-last-message")
        .arg(&output)
        .arg("-")
        .stdin(prompt)
        .stdout(Stdio::null())
        .stderr(log.try_clone()?)
        .spawn()
        .context("No se pudo iniciar Codex")?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Codex tardó más de dos minutos");
        }
        thread::sleep(Duration::from_millis(200));
    };
    ensure!(status.success(), "Codex terminó con {status}");
    let batch: Batch = serde_json::from_reader(fs::File::open(output)?)
        .context("La respuesta de Codex no coincide con el esquema")?;
    ensure!(
        batch.ejercicios.len() <= 8,
        "Codex devolvió demasiados ejercicios"
    );
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for (index, item) in batch.ejercicios.into_iter().enumerate() {
        let id = match &item {
            Recommendation::Existing(existing) => existing.id.clone(),
            Recommendation::Generated(_) if active_filters => continue,
            Recommendation::Generated(_) => format!("generado/{boundary}/{index}"),
        };
        if matches!(item.resolve(&id, &filters), Ok(Some(_))) && seen.insert(id.clone()) {
            items.push((id, item));
        }
    }
    ensure!(!items.is_empty(), "Codex no devolvió ejercicios válidos");
    Ok(items)
}
