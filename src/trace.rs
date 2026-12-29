use crate::db;
use axum::{Json, Router, routing::post};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::{Arc, Mutex},
    time::Instant,
};

fn content_enabled() -> bool {
    std::env::var("BASE_LOG_TERMS").as_deref() != Ok("0")
}

// Keep untrusted text within its own indented block and escape terminal controls.
fn block(text: &str) -> String {
    let mut out = String::from("\n    │ ");
    for ch in text.chars() {
        match ch {
            '\n' => out.push_str("\n    │ "),
            c if c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}') => {
                out.extend(c.escape_default())
            }
            c => out.push(c),
        }
    }
    out
}

fn formatted(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(data @ (Value::Object(_) | Value::Array(_))) => {
            block(&serde_json::to_string_pretty(&data).unwrap())
        }
        _ => block(text),
    }
}

pub fn term(text: &str) -> String {
    if text.is_empty() || !content_enabled() {
        return String::new();
    }
    let mut excerpt: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(96)
        .collect();
    if text.chars().count() > 96 {
        excerpt.push('…');
    }
    format!(" {excerpt:?}")
}

// Standard ChatGPT Codex credits per million tokens, checked 2026-12-27.
// https://help.openai.com/en/articles/12642688
#[derive(Default, Debug)]
struct Turn {
    model: Option<String>,
    input: Option<u64>,
    cached: Option<u64>,
    output: Option<u64>,
}

impl Turn {
    fn credits(&self) -> Option<f64> {
        let (read, reuse, write) = match self.model.as_deref()? {
            "gpt-6.1-terra" => (25., 1.25, 125.),
            "gpt-6.2-sol" => (50., 2.5, 250.),
            "gpt-6-luna" => (2.5, 0.25, 12.5),
            "gpt-6.3-astra" => (200., 10., 1_000.),
            _ => return None,
        };
        let cached = self.cached?;
        let uncached = self.input?.checked_sub(cached)?;
        Some(
            (uncached as f64 * read + cached as f64 * reuse + self.output? as f64 * write)
                / 1_000_000.,
        )
    }
}

#[derive(Default, Debug)]
struct Counts {
    turns: Vec<Turn>,
    calls: u64,
    responses: u64,
    searches: u64,
    details: u64,
    misses: u64,
    web: u64,
    mcp_ms: f64,
    output: u64,
    model: Option<String>,
}

#[derive(Clone)]
pub struct Batch {
    job: i64,
    number: usize,
    offset: usize,
    stage: &'static str,
    turn: Option<usize>,
    counts: Arc<Mutex<Counts>>,
}

impl fmt::Display for Batch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.job == 0 {
            return write!(f, "CLI · batch {}{}", self.number, self.stage);
        }
        write!(
            f,
            "Import #{} · batch {}{}",
            self.job, self.number, self.stage
        )
    }
}

impl Batch {
    pub fn new(job: i64, number: usize, offset: usize) -> Self {
        Self {
            job,
            number,
            offset,
            stage: "",
            turn: None,
            counts: Default::default(),
        }
    }
    // A batch may have two concurrent collectors plus a fallback. Allocate
    // the slot before launching the CLI so failures leave an unpriced turn.
    pub fn turn(&self, requested: Option<&str>) -> Self {
        let mut counts = self.counts.lock().unwrap();
        let slot = counts.turns.len();
        counts.turns.push(Turn {
            model: requested.map(String::from),
            ..Turn::default()
        });
        Self {
            turn: Some(slot),
            ..self.clone()
        }
    }
    pub fn usage(&self) -> Value {
        let counts = self.counts.lock().unwrap();
        let Some(t) = counts.turns.last() else {
            return Value::Null;
        };
        serde_json::json!({"model":t.model,"input":t.input,"cached":t.cached,"output":t.output,"credits":t.credits(),"requests":counts.calls.max(counts.responses)})
    }
    pub fn latest_model(&self) -> Option<String> {
        self.counts.lock().unwrap().turns.last()?.model.clone()
    }
    pub fn stage(&self, stage: &'static str) -> Self {
        Self {
            stage,
            ..self.clone()
        }
    }
    pub fn content(&self, label: &str, text: &str) {
        if content_enabled() && !text.is_empty() {
            activity!("{self} · {label}{}", formatted(text));
        }
    }

    pub fn first_sentence(&self) -> usize {
        self.offset + 1
    }
    pub fn chat_request(&self) {
        self.counts.lock().unwrap().calls += 1;
    }
    pub fn output(&self, tokens: &Value) {
        self.counts.lock().unwrap().output += tokens.as_u64().unwrap_or_default();
    }
    pub fn record(&self, db: &Connection, seconds: f64) -> anyhow::Result<()> {
        let c = self.counts.lock().unwrap();
        let calls = c.calls.max(c.responses);
        let tx = db.unchecked_transaction()?;
        tx.execute("INSERT INTO import_metrics(job_id,batch,requests,searches,details,misses,web,mcp_ms,seconds,output)
            VALUES(?,?,?,?,?,?,?,?,?,?)",
            params![self.job,self.number,calls,c.searches,c.details,c.misses,c.web,c.mcp_ms,seconds,c.output])?;
        for turn in &c.turns {
            tx.execute(
                "INSERT INTO import_turns(job_id,batch,model,input,cached,output,estimated_credits)
                        VALUES(?,?,?,?,?,?,?)",
                params![
                    self.job,
                    self.number,
                    turn.model,
                    turn.input,
                    turn.cached,
                    turn.output,
                    turn.credits()
                ],
            )?;
        }
        tx.commit()?;
        let observed = if calls == 0 {
            "unavailable".to_owned()
        } else {
            calls.to_string()
        };
        let model = c
            .model
            .as_deref()
            .map(|s| format!(" · model {s:?}"))
            .unwrap_or_default();
        activity!(
            "{self}{model} · model requests {observed} · MCP {} ({} searches, {} empty, {} lookups) · web {} · tool time {:.1} ms within {seconds:.2}s",
            c.searches + c.details,
            c.searches,
            c.misses,
            c.details,
            c.web,
            c.mcp_ms
        );
        Ok(())
    }
}

pub fn totals(db: &Connection, id: i64) -> anyhow::Result<()> {
    let mut usage = db.prepare(
        "SELECT coalesce(model,'unknown'), count(*), count(estimated_credits), total(estimated_credits),
            CASE WHEN count(input)=count(*) THEN sum(input) END,
            CASE WHEN count(output)=count(*) THEN sum(output) END
         FROM import_turns WHERE job_id=? GROUP BY model ORDER BY model")?;
    let mut rows = usage.query([id])?;
    let mut parts = Vec::new();
    let mut total = 0.;
    let mut unpriced = 0;
    while let Some(row) = rows.next()? {
        let model: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        let priced: i64 = row.get(2)?;
        let credits: f64 = row.get(3)?;
        let input: Option<u64> = row.get(4)?;
        let output: Option<u64> = row.get(5)?;
        if let (Some(input), Some(output)) = (input, output) {
            let tokens = input + output;
            activity!(
                "Import #{id} · {model} cumulative · {tokens} tokens · {input} input · {output} output"
            );
        }
        total += credits;
        unpriced += count - priced;
        if priced > 0 {
            parts.push(format!("{model} {credits:.4}"));
        }
    }
    if !parts.is_empty() || unpriced > 0 {
        let breakdown = parts.join(", ");
        if unpriced > 0 {
            activity!(
                "Import #{id} · standard credit estimate incomplete · {unpriced} unpriced turns · {breakdown}"
            );
        } else {
            activity!("Import #{id} · estimated standard credits {total:.4} · {breakdown}");
        }
    }
    let sql = "SELECT count(*),total(requests),total(searches),total(details),total(web),
        total(mcp_ms),total(seconds),total(output),total(requests=0),
        (SELECT count(*) FROM import_batches b WHERE b.job_id=?1 AND NOT EXISTS
          (SELECT 1 FROM import_metrics m WHERE m.job_id=b.job_id AND m.batch=(SELECT count(*) FROM import_batches x
            WHERE x.job_id=b.job_id AND x.first_sentence<=b.first_sentence)))
        FROM import_metrics WHERE job_id=?1";
    db.query_row(sql, [id], |row| {
        let n=|i:usize|row.get::<_,f64>(i);
        let calls=n(1)?;
        let searches=n(2)?;
        let details=n(3)?;
        let unknown=n(8)? as i64 + row.get::<_,i64>(9)?;
        let qualifier = if unknown>0 {format!(" · partial coverage, missing telemetry for {unknown} batch attempts")} else {String::new()};
        let attempts=row.get::<_,i64>(0)? + row.get::<_,i64>(9)?;
        activity!("Import #{id} · cumulative totals · {attempts} batch attempts · model requests {calls} · MCP {} ({searches} searches, {details} lookups) · web {} · {} output tokens · MCP {:.1} ms within {:.1}s analysis{qualifier}",
            searches+details,n(4)?,n(7)?,n(5)?,n(6)?);
        Ok(())
    })?;
    Ok(())
}

// Codex JSONL exposes one turn even when the model makes several round trips.
// Its per-process OTLP stream distinguishes requests from tool calls and startup traffic.
pub struct Collector {
    pub config: String,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Collector {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Collector {
    pub async fn start(batch: Batch) -> std::io::Result<Self> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = Router::new().route(
            "/v1/logs",
            post(move |Json(data): Json<Value>| async move {
                for resource in array(&data["resourceLogs"]) {
                    for scope in array(&resource["scopeLogs"]) {
                        for event in array(&scope["logRecords"]) {
                            batch.telemetry(event);
                        }
                    }
                }
                Json(serde_json::json!({}))
            }),
        );
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let config = format!(
            r#"otel.exporter={{otlp-http={{endpoint="http://{addr}/v1/logs",protocol="json"}}}}"#
        );
        Ok(Self { config, task })
    }
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

impl Batch {
    fn telemetry(&self, event: &Value) {
        // Never retain the raw records. They can include account and tool content.
        let attr = |key: &str| {
            array(&event["attributes"])
                .iter()
                .find(|v| v["key"] == key)
                .and_then(|v| {
                    v["value"]["stringValue"]
                        .as_str()
                        .or_else(|| v["value"]["intValue"].as_str())
                })
                .unwrap_or_default()
        };
        let name = attr("event.name");
        if name == "codex.websocket_request"
            || (name == "codex.api_request" && attr("endpoint").ends_with("/responses"))
        {
            let mut counts = self.counts.lock().unwrap();
            counts.calls += 1;
            if !attr("model").is_empty() {
                let model = attr("model");
                if let Some(slot) = self.turn {
                    counts.turns[slot].model = Some(model.to_owned());
                }
                match &mut counts.model {
                    None => counts.model = Some(model.to_owned()),
                    Some(list) if !list.split(", ").any(|s| s == model) => {
                        list.push_str(", ");
                        list.push_str(model);
                    }
                    _ => {}
                }
            }
        } else if name == "codex.sse_event" && attr("event.kind") == "response.completed" {
            let mut counts = self.counts.lock().unwrap();
            counts.responses += 1;
        }
    }
}

pub fn usage(input: &Value, output: &Value, cached: &Value) -> String {
    let (Some(input), Some(output)) = (input.as_u64(), output.as_u64()) else {
        return String::new();
    };
    let cache = cached
        .as_u64()
        .map(|n| format!(" ({n} cached)"))
        .unwrap_or_default();
    format!(" · {input} input tokens{cache} · {output} output tokens")
}

pub struct Events<'a> {
    batch: &'a Batch,
    lines: &'a [String],
    open: HashMap<String, (Instant, String)>,
    finished: HashSet<String>,
    origins: HashMap<i64, String>,
    active_since: Option<Instant>,
}

impl<'a> Events<'a> {
    pub fn new(batch: &'a Batch, lines: &'a [String]) -> Self {
        Self {
            batch,
            lines,
            open: HashMap::new(),
            finished: HashSet::new(),
            origins: HashMap::new(),
            active_since: None,
        }
    }

    fn context(&self, args: &Value) -> String {
        let declared = term(args["parent"].as_str().unwrap_or_default());
        if !declared.is_empty() {
            return format!("parent{declared}");
        }
        let q = db::normalize(args["q"].as_str().unwrap_or_default());
        if !q.is_empty() {
            for (i, line) in self.lines.iter().enumerate() {
                let normalized = db::normalize(line);
                if let Some(start) = normalized.find(&q) {
                    let before = normalized[..start].chars().count();
                    let excerpt = normalized
                        .chars()
                        .skip(before.saturating_sub(32))
                        .take(90)
                        .collect::<String>();
                    return format!(
                        "match in sentence {}{}",
                        self.batch.offset + i + 1,
                        term(&excerpt)
                    );
                }
            }
        }
        "batch context".into()
    }

    fn call(&self, item: &Value) -> Option<String> {
        let args = &item["arguments"];
        match item["tool"].as_str()? {
            "search" => {
                let kind = term(args["kind"].as_str().unwrap_or_default());
                Some(format!(
                    "base.search{}{} · {}",
                    term(args["q"].as_str().unwrap_or_default()),
                    kind,
                    self.context(args)
                ))
            }
            "get_entry" => {
                let id = args["id"].as_i64()?;
                let origin = self
                    .origins
                    .get(&id)
                    .map(|s| format!(" · returned by {s}"))
                    .unwrap_or_default();
                Some(format!(
                    "base.get_entry #{id}{origin} · {}",
                    self.context(args)
                ))
            }
            _ => None,
        }
    }

    fn results(&mut self, item: &Value, id: &str) -> String {
        let result = &item["result"];
        let decoded = result["content"][0]["text"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        let data = decoded.as_ref().unwrap_or(&result["structured_content"]);
        if !data.is_null() && content_enabled() {
            self.batch
                .content(&format!("MCP [{id}] result to Codex"), &data.to_string());
        }
        let search = item["tool"] == "search";
        let Some(rows) = data[if search { "items" } else { "children" }].as_array() else {
            return "completed".into();
        };
        if search && rows.is_empty() {
            self.batch.counts.lock().unwrap().misses += 1;
            return "no match".into();
        }
        let mut names = vec![];
        for row in rows {
            if let Some(entry) = row["id"].as_i64() {
                let label = format!("#{entry}{}", term(row["text"].as_str().unwrap_or_default()));
                self.origins.insert(entry, format!("MCP [{id}]"));
                if names.len() < 3 {
                    names.push(label)
                }
            }
        }
        if rows.len() > names.len() {
            names.push("…".into());
        }
        let label = if search {
            "matches".into()
        } else {
            format!(
                "{} children",
                term(data["text"].as_str().unwrap_or_default())
            )
        };
        format!("{label} {} {}", rows.len(), names.join(", "))
    }

    pub fn event(&mut self, event: &Value) -> Option<String> {
        let item = &event["item"];
        let start = match event["type"].as_str()? {
            "turn.failed" => return Some("Codex turn failed".into()),
            "turn.completed" => {
                let u = &event["usage"];
                self.batch.output(&u["output_tokens"]);
                if let Some(slot) = self.batch.turn {
                    let mut counts = self.batch.counts.lock().unwrap();
                    let turn = &mut counts.turns[slot];
                    turn.input = u["input_tokens"].as_u64();
                    turn.cached = u["cached_input_tokens"].as_u64();
                    turn.output = u["output_tokens"].as_u64();
                }
                return Some(format!(
                    "Codex turn completed{}",
                    usage(
                        &u["input_tokens"],
                        &u["output_tokens"],
                        &u["cached_input_tokens"]
                    )
                ));
            }
            "item.started" => true,
            "item.completed" => false,
            _ => return None,
        };
        let raw = item["id"].as_str()?;
        let id = raw.strip_prefix("item_").unwrap_or(raw);
        if id.len() > 64
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || self.finished.contains(id)
        {
            return None;
        }
        if item["type"] == "agent_message" && !start && item["phase"] == "commentary" {
            self.finished.insert(id.to_owned());
            if content_enabled()
                && let Some(text) = item["text"].as_str()
            {
                return Some(format!("Codex message [{id}]{}", block(text)));
            }
            return None;
        }
        if item["type"] == "web_search" {
            if start {
                self.batch.counts.lock().unwrap().web += 1;
                return Some(format!(
                    "Web search [{id}]{}",
                    term(item["query"].as_str().unwrap_or_default())
                ));
            }
            return None;
        }
        if item["type"] != "mcp_tool_call" || item["server"] != "base" {
            return None;
        }
        let now = Instant::now();
        if !self.open.contains_key(id) {
            let call = self.call(item)?;
            if content_enabled() {
                self.batch.content(
                    &format!("Codex tool request [{id}] · {call}"),
                    &item["arguments"].to_string(),
                );
            }
            let mut counts = self.batch.counts.lock().unwrap();
            if item["tool"] == "search" {
                counts.searches += 1;
            } else {
                counts.details += 1;
            }
            self.active_since.get_or_insert(now);
            self.open.insert(id.to_owned(), (now, call));
        }
        if start {
            return None;
        }
        self.finished.insert(id.to_owned());
        let (at, call) = self.open.remove(id)?;
        if self.open.is_empty()
            && let Some(first) = self.active_since.take()
        {
            self.batch.counts.lock().unwrap().mcp_ms += (now - first).as_secs_f64() * 1000.;
        }
        let result = if item["status"] == "failed"
            || !item["error"].is_null()
            || item["result"]["isError"] == true
        {
            "failed".into()
        } else {
            self.results(item, id)
        };
        Some(format!(
            "  MCP [{id}] {call} → {result} · {:.1} ms",
            (now - at).as_secs_f64() * 1000.
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn log_content_preserves_long_strings_and_escapes_terminal_controls() {
        let long = "niño".repeat(200);
        let output = formatted(&json!({"meaning":long,"terms":["test"]}).to_string());
        assert!(output.contains(&long));
        assert!(
            output
                .lines()
                .skip(1)
                .all(|line| line.starts_with("    │ "))
        );
        let unsafe_text = block("first\nsecond\r\u{1b}[2J");
        assert!(!unsafe_text.contains(['\r', '\u{1b}']));
        assert!(unsafe_text.contains("\n    │ second"));
    }

    #[test]
    fn only_visible_codex_commentary_is_logged_as_a_message() {
        let batch = Batch::new(8, 1, 0);
        let mut events = Events::new(&batch, &[]);
        let mut message = json!({"type":"item.completed","item":{"id":"item_12","type":"agent_message","phase":"commentary","text":"Looking up papas fritas."}});
        let result = events.event(&message);
        if content_enabled() {
            assert!(result.unwrap().contains("Looking up papas fritas."));
        } else {
            assert!(result.is_none());
        }
        assert!(events.event(&message).is_none());
        message["item"]["id"] = json!("item_13");
        message["item"]["phase"] = json!("final_answer");
        assert!(events.event(&message).is_none());
        message["item"]["type"] = json!("reasoning");
        assert!(events.event(&message).is_none());
    }

    #[test]
    fn count_model_requests_without_counting_discovery_or_responses_twice() {
        let batch = Batch::new(7, 1, 0);
        for (name, endpoint, kind) in [
            ("codex.api_request", "/models", ""),
            ("codex.websocket_request", "", ""),
            ("codex.sse_event", "", "response.completed"),
            ("codex.api_request", "/v1/responses", ""),
            ("codex.sse_event", "", "response.completed"),
            ("codex.tool_result", "", ""),
        ] {
            batch.telemetry(&json!({"attributes":[
                {"key":"event.name","value":{"stringValue":name}},
                {"key":"endpoint","value":{"stringValue":endpoint}},
                {"key":"event.kind","value":{"stringValue":kind}}
            ]}));
        }
        let c = batch.counts.lock().unwrap();
        assert_eq!(c.calls, 2);
        assert_eq!(c.responses, 2);
    }

    #[test]
    fn parallel_searches_and_follow_up_are_correlated() {
        let batch = Batch::new(4, 2, 5);
        let lines = vec!["Me gustan las papas fritas.".to_owned()];
        let mut events = Events::new(&batch, &lines);
        let search = |id: &str, q: &str| {
            json!({"type":"item.started","item":{
                "type":"mcp_tool_call","server":"base","id":id,"tool":"search","arguments":{"q":q}
            }})
        };
        let mut one = search("item_1", "papas fritas");
        let mut two = search("item_2", "otra cosa");
        assert!(events.event(&one).is_none());
        assert!(events.event(&two).is_none());
        two["type"] = json!("item.completed");
        two["item"]["result"] = json!({"structured_content":{"items":[]}});
        assert!(events.event(&two).unwrap().contains("no match"));
        assert!(events.event(&two).is_none());
        one["type"] = json!("item.completed");
        one["item"]["result"] = json!({"content":[{"text":json!({"items":[{"id":51,"text":"papas fritas"}]}).to_string()}]});
        let msg = events.event(&one).unwrap();
        assert!(msg.contains("match in sentence 6") && msg.contains("#51"));
        let detail = json!({"type":"item.completed","item":{"server":"base","type":"mcp_tool_call","id":"item_3","tool":"get_entry",
            "arguments":{"id":51},"result":{"structured_content":{"source":"private document","children":[{"id":52}]}}}});
        let msg = events.event(&detail).unwrap();
        assert!(msg.contains("returned by MCP [1]") && msg.contains("#52"));
        assert!(!msg.contains("private document"));
        assert!(events.active_since.is_none());
        let c = batch.counts.lock().unwrap();
        assert_eq!((c.searches, c.misses, c.details), (2, 1, 1));
    }

    #[test]
    fn stages_share_output_counts_and_distinguish_their_logs() {
        let batch = Batch::new(1, 2, 5);
        let luna = batch.stage(" · Luna vocabulary");
        let astra = batch.stage(" · Astra grammar");
        luna.output(&json!(35));
        astra.output(&json!(42));
        assert_ne!(luna.to_string(), astra.to_string());
        assert_eq!(batch.counts.lock().unwrap().output, 77);
    }

    #[test]
    fn parallel_turns_and_fallback_are_priced_independently() {
        let db = db::open(":memory:").unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        db.execute(
            "INSERT INTO imports(id,label,provider,split) VALUES(1,'a','codex',1)",
            [],
        )
        .unwrap();
        let batch = Batch::new(1, 1, 0);
        let luna = batch.turn(Some("gpt-6-luna"));
        let astra = batch.turn(Some("gpt-6.3-astra"));
        let finish = |turn: &Batch, input: u64, cached: u64, output: u64| {
            Events::new(turn, &[]).event(&json!({"type":"turn.completed","usage":{
                "input_tokens":input, "cached_input_tokens":cached, "output_tokens":output
            }}));
        };
        finish(&astra, 56100, 0, 10936);
        finish(&luna, 51983, 0, 2930);
        let fallback = batch.turn(None);
        fallback.telemetry(&json!({"attributes":[
            {"key":"event.name","value":{"stringValue":"codex.websocket_request"}},
            {"key":"model","value":{"stringValue":"gpt-6.3-astra"}}
        ]}));
        finish(&fallback, 1000, 500, 100);
        batch.record(&db, 1.).unwrap();
        totals(&db, 1).unwrap();
        let (n, cost): (u64, f64) = db
            .query_row(
                "SELECT count(*), sum(estimated_credits) FROM import_turns WHERE job_id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(n, 3);
        assert!((cost - (22.3225825 + 0.205)).abs() < 1e-9);
        db.execute("DELETE FROM imports", []).unwrap();
        assert!(
            !db.prepare("SELECT 1 FROM import_turns")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }

    #[test]
    fn compact_rates_distinguish_cached_input_and_output() {
        for (name, expected) in [
            ("gpt-6-luna", 15.25),
            ("gpt-6.1-terra", 151.25),
            ("gpt-6.2-sol", 302.5),
            ("gpt-6.3-astra", 1210.),
        ] {
            let turn = Turn {
                model: Some(name.into()),
                input: Some(2_000_000),
                cached: Some(1_000_000),
                output: Some(1_000_000),
            };
            assert_eq!(turn.credits(), Some(expected));
        }
    }

    #[test]
    fn incomplete_or_unknown_usage_is_not_reported_as_free() {
        let mut turn = Turn {
            model: Some("other-model".into()),
            input: Some(10),
            cached: Some(0),
            output: Some(1),
        };
        assert_eq!(turn.credits(), None);
        turn.model = Some("gpt-6-luna".into());
        turn.cached = Some(11);
        assert_eq!(turn.credits(), None);
        turn.cached = None;
        assert_eq!(turn.credits(), None);
    }

    #[test]
    fn batch_attempts_accumulate_per_job_without_storing_prompts() {
        let db = db::open(":memory:").unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        db.execute(
            "INSERT INTO imports(id,label,provider) VALUES(4,'a','codex'),(5,'b','model')",
            [],
        )
        .unwrap();
        for (job, number) in [(4, 1), (4, 2), (4, 2), (5, 1)] {
            let batch = Batch::new(job, number, 0);
            batch.chat_request();
            batch.record(&db, 1.).unwrap();
        }
        totals(&db, 4).unwrap();
        let (n, seconds): (i64, f64) = db
            .query_row(
                "SELECT sum(requests),sum(seconds) FROM import_metrics WHERE job_id=4",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((n, seconds), (3, 3.));
    }
}
