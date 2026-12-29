//! Choose one exact reading of an expression with several saved analyses.
//! Leave all stored links intact for reverse lookups and future review.
use super::normalize;
use serde_json::Value;

pub(super) fn resolve(text: &str, children: &mut Vec<Value>) -> bool {
    let parts: Vec<_> = children.iter().filter(|v| v["role"] == "part").collect();
    let normalized = normalize(text);
    let words = normalized.split_whitespace().collect::<Vec<_>>();
    if words.len() < 2 || parts.len() < 2 {
        return false;
    }
    let mut options = vec![Vec::new(); words.len()];
    let mut cursor = 0;
    for (i, part) in parts.iter().enumerate() {
        let name = normalize(part["text"].as_str().unwrap_or(""));
        let tokens = name.split_whitespace().collect::<Vec<_>>();
        if tokens.is_empty() || tokens.len() >= words.len() {
            return false;
        }
        // The initial links must cover the original phrase in order. Later
        // links can add a nested phrase or split a phrase into smaller parts.
        let start = if cursor < words.len() {
            if !words[cursor..].starts_with(&tokens) {
                return false;
            }
            let start = cursor;
            cursor += tokens.len();
            start
        } else {
            let mut matches = words
                .windows(tokens.len())
                .enumerate()
                .filter(|(_, w)| *w == tokens);
            let Some((offset, _)) = matches.next() else {
                return false;
            };
            if matches.next().is_some() {
                return false;
            }
            offset
        };
        // Shared words with different senses require contextual judgment.
        if options[start]
            .iter()
            .any(|&(end, _)| end == start + tokens.len())
        {
            return false;
        }
        options[start].push((start + tokens.len(), i));
    }
    if cursor != words.len() {
        return false;
    }
    // Minimize the number of constituents, retaining the earlier analysis
    // when two crossing expressions give equally compact complete paths.
    let mut cost = vec![usize::MAX; words.len() + 1];
    let mut path = vec![None; words.len()];
    cost[words.len()] = 0;
    for left in (0..words.len()).rev() {
        for &(right, i) in &options[left] {
            if cost[right].saturating_add(1) < cost[left] {
                cost[left] = cost[right] + 1;
                path[left] = Some((right, i));
            }
        }
    }
    if cost[0] >= parts.len() {
        return false;
    }
    let mut used = vec![false; parts.len()];
    let mut result: Vec<_> = children
        .iter()
        .filter(|v| v["role"] != "part")
        .cloned()
        .collect();
    let mut pos = 0;
    while let Some(&Some((right, i))) = path.get(pos) {
        used[i] = true;
        result.push(parts[i].clone());
        pos = right;
    }
    for (i, part) in parts.iter().enumerate() {
        if !used[i] && part["kind"] == "expression" {
            let mut item = (*part).clone();
            item["role"] = "alternative".into();
            result.push(item);
        }
    }
    *children = result;
    true
}

#[cfg(test)]
mod tests {
    use super::resolve;
    use serde_json::json;

    #[test]
    fn leave_uncertain_locations_and_conflicting_senses_intact() {
        for (text, words, extra) in [
            (
                "poco a poco a poco",
                vec!["poco", "a", "poco", "a", "poco"],
                "poco a poco",
            ),
            ("un banco", vec!["un", "banco"], "banco"),
            ("los tres días", vec!["los", "días"], "tres días"),
        ] {
            let mut children: Vec<_> = words
                .into_iter()
                .map(|w| json!({"kind":"word", "text":w, "role":"part"}))
                .collect();
            children.push(json!({"kind":if extra.contains(' '){"expression"}else{"word"}, "text":extra, "role":"part","sense":"other"}));
            let original = children.clone();
            assert!(!resolve(text, &mut children));
            assert_eq!(children, original);
        }
    }
}
