use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Count {
    occurrences: usize,
    sentences: usize,
    docs: HashSet<i64>,
    expressions: usize,
}

type Graph = HashMap<i64, Vec<i64>>;

// A sentence may have several valid breakdowns. Count repeated siblings,
// but don't multiply a component reached through overlapping analyses.
fn members(
    id: i64,
    graph: &Graph,
    roots: &HashMap<i64, i64>,
    seen: &mut HashSet<i64>,
) -> HashMap<i64, usize> {
    let mut result = HashMap::new();
    if !seen.insert(id) {
        return result;
    }
    for &child in graph.get(&id).into_iter().flatten() {
        for (k, v) in members(child, graph, roots, seen) {
            let count = result.entry(k).or_insert(0usize);
            *count = count.saturating_add(v);
        }
    }
    result.insert(id, 1);
    if let Some(&root) = roots.get(&id) {
        result.insert(root, 1);
    }
    seen.remove(&id);
    result
}

pub(super) fn rebuild(db: &Connection) -> Result<()> {
    let mut counts = HashMap::<i64, Count>::new();
    let mut sentences = vec![];
    let mut expressions = vec![];
    let mut documents = HashSet::new();
    let mut stmt = db.prepare(
        "SELECT id,kind,normalized FROM entries WHERE kind<>'form' OR EXISTS(SELECT 1 FROM links WHERE child=entries.id)",
    )?;
    let mut names = HashMap::<i64, String>::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id = r.get(0)?;
        match r.get_ref(1)?.as_str()? {
            "document" => {
                documents.insert(id);
            }
            "sentence" => sentences.push((id, r.get::<_, String>(2)?)),
            "expression" => {
                expressions.push(id);
                names.insert(id, r.get(2)?);
            }
            _ => {
                names.insert(id, r.get(2)?);
            }
        }
    }
    let mut graph = Graph::new();
    let mut docs = Graph::new();
    let mut parts = HashMap::<i64, usize>::new();
    let mut roots = HashMap::new();
    let mut stmt=db.prepare("SELECT parent,child,role FROM links WHERE role!='base' UNION ALL SELECT id,family,'base' FROM learning WHERE family IS NOT NULL UNION ALL SELECT DISTINCT form,verb,'base' FROM conjugations")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let p: i64 = r.get(0)?;
        let c: i64 = r.get(1)?;
        let role = r.get_ref(2)?.as_str()?;
        if role == "base" {
            roots.insert(p, c);
            continue;
        }
        if role == "part" {
            *parts.entry(p).or_default() += 1;
        }
        if documents.contains(&p) {
            docs.entry(c).or_default().push(p)
        } else {
            graph.entry(p).or_default().push(c)
        }
    }
    let mut total = 0;
    for (id, text) in sentences {
        let words = text
            .split_whitespace()
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .count();
        let parents = docs.get(&id).map(Vec::as_slice).unwrap_or_default();
        let times = parents.len().max(1);
        total += words * times;
        let mut occurrences = members(id, &graph, &HashMap::new(), &mut HashSet::new());
        // Cap alternate paths at the number of visible occurrences, keeping
        // constructed analyses (e.g. de + el in del) even without an exact span.
        for (key, n) in occurrences.iter_mut() {
            if *n > 1
                && let Some(name) = names.get(key)
            {
                let count = text
                    .match_indices(name)
                    .filter(|(i, _)| {
                        text[..*i]
                            .chars()
                            .next_back()
                            .is_none_or(|c| !c.is_alphanumeric())
                            && text[*i + name.len()..]
                                .chars()
                                .next()
                                .is_none_or(|c| !c.is_alphanumeric())
                    })
                    .count();
                if count > 0 {
                    *n = (*n).min(count);
                }
            }
        }
        for (form, n) in occurrences.clone() {
            if let Some(&root) = roots.get(&form) {
                *occurrences.entry(root).or_default() += n;
            }
        }
        for (key, n) in occurrences {
            let count = counts.entry(key).or_default();
            count.occurrences += n * times;
            count.sentences += 1;
            count.docs.extend(parents);
        }
    }
    for id in expressions {
        for &key in members(id, &graph, &roots, &mut HashSet::new()).keys() {
            if key != id {
                counts.entry(key).or_default().expressions += 1;
            }
        }
    }
    db.execute("DELETE FROM corpus", [])?;
    let mut stmt = db.prepare("INSERT INTO corpus VALUES(?,?,?,?,?,?,?)")?;
    for (id, c) in counts {
        stmt.execute(params![
            id,
            c.occurrences,
            c.sentences,
            c.docs.len(),
            c.expressions,
            parts.remove(&id).unwrap_or_default(),
            total
        ])?;
    }
    for (id, n) in parts {
        stmt.execute(params![id, 0, 0, 0, 0, n, total])?;
    }
    Ok(())
}
