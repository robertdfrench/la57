use std::io::{self, BufRead, Write};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::deck::{self, Exercise, Filters, Form};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    verbo: Option<String>,
    forma: Option<Form>,
    tipo: Option<Exercise>,
    id: Option<String>,
    limite: Option<usize>,
    desde: Option<usize>,
}

pub fn run() -> Result<()> {
    let mut sink = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let response = match serde_json::from_str::<Value>(&line?) {
            Ok(request) => dispatch(request),
            Err(_) => Some(error(Value::Null, -32700, "JSON inválido")),
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut sink, &response)?;
            writeln!(sink)?;
            sink.flush()?;
        }
    }
    Ok(())
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message}})
}

fn dispatch(request: Value) -> Option<Value> {
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0" || method.is_none() {
        return Some(error(request["id"].clone(), -32600, "Solicitud inválida"));
    }
    let id = request.get("id")?.clone();
    let params = &request["params"];
    let result = match method? {
        "initialize" => {
            let version = match params["protocolVersion"].as_str() {
                Some(version @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")) => {
                    version
                }
                _ => "2025-11-25",
            };
            json!({"protocolVersion":version, "capabilities":{"tools":{}},
                "serverInfo":{"name":env!("CARGO_PKG_NAME"),"version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => tools(),
        "tools/call" => {
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match query(params["name"].as_str().unwrap_or_default(), args) {
                Ok(data) => json!({"content":[{"type":"text","text":data.to_string()}]}),
                Err(error) => {
                    json!({"isError":true,"content":[{"type":"text","text":error.to_string()}]})
                }
            }
        }
        _ => return Some(error(id, -32601, "Método desconocido")),
    };
    Some(json!({"jsonrpc":"2.0", "id":id, "result":result}))
}

fn tools() -> Value {
    let page =
        json!({"type":"integer","minimum":0,"description":"Posición inicial, empezando en cero"});
    let limit = json!({"type":"integer","minimum":1,"maximum":30});
    json!({"tools":[
        {"name":"listar_verbos","description":"Lista por página los infinitivos del catálogo de español mexicano.",
            "inputSchema":{"type":"object","additionalProperties":false,
                "properties":{"desde":page,"limite":limit}}},
        {"name":"buscar_ejercicios","description":"Busca ejercicios de un verbo por forma y tipo. Devuelve la consigna y el ID.",
            "inputSchema":{"type":"object","additionalProperties":false,"required":["verbo"],
                "properties":{"verbo":{"type":"string"},"desde":page,"limite":limit,
                    "forma":{"type":"string","enum":["present","preterite","imperfect","future","conditional","present-subjunctive","imperfect-subjunctive","gerund","participle"]},
                    "tipo":{"type":"string","enum":["conjugation","nonfinite","sentence"]}}}},
        {"name":"obtener_ejercicio","description":"Recupera un ejercicio del catálogo y su respuesta por ID exacto.",
            "inputSchema":{"type":"object","additionalProperties":false,"required":["id"],
                "properties":{"id":{"type":"string"}}}}
    ]})
}

fn query(name: &str, args: Value) -> Result<Value> {
    let args: Query = serde_json::from_value(args)?;
    let offset = args.desde.unwrap_or(0);
    let limit = args.limite.unwrap_or(20);
    ensure!(
        (1..=30).contains(&limit),
        "El límite debe estar entre 1 y 30"
    );
    let filters = Filters {
        forms: args.forma.into_iter().collect(),
        exercises: args.tipo.into_iter().collect(),
        ..Filters::default()
    };
    match name {
        "listar_verbos" => Ok(page(filters.names(), offset, limit)),
        "buscar_ejercicios" => {
            let verb = args.verbo.context("Indica un verbo")?;
            Ok(page(
                deck::cards(&verb, &filters)?
                    .iter()
                    .map(|card| card.summary()),
                offset,
                limit,
            ))
        }
        "obtener_ejercicio" => {
            let id = args.id.context("Indica el ID del ejercicio")?;
            let (verb, _) = id.split_once('/').context("ID de ejercicio inválido")?;
            let card = deck::cards(verb, &Filters::default())?
                .into_iter()
                .find(|card| card.id == id)
                .context("Ejercicio desconocido")?;
            Ok(
                json!({"ejercicio":card.summary(),"respuesta":card.answer,"oracion":card.sentence,"sujeto":card.subject}),
            )
        }
        _ => bail!("Herramienta desconocida"),
    }
}

fn page<T: serde::Serialize>(items: impl Iterator<Item = T>, offset: usize, limit: usize) -> Value {
    let mut items = items.skip(offset).take(limit + 1);
    let results: Vec<_> = items.by_ref().take(limit).collect();
    let next = items.next().and_then(|_| offset.checked_add(limit));
    json!({"resultados":results,"siguiente":next})
}
