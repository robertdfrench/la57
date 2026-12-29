use axum::{
    Router,
    http::header::{CACHE_CONTROL, CONTENT_TYPE},
    response::Html,
    routing::get,
};
use pulldown_cmark::{Options, Parser, html};

const REFERENCE: &str = include_str!("../docs/api.md");

fn page(build: &str) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_HEADING_ATTRIBUTES;
    let mut body = String::new();
    html::push_html(&mut body, Parser::new_ext(REFERENCE, options));
    include_str!("../docs/api.html")
        .replace("{{build}}", build)
        .replace("{{reference}}", &body)
}

pub fn routes(build: &str) -> Router<crate::Store> {
    let rendered = page(build);
    Router::new()
        .route(
            "/api/docs",
            get(move || async move { ([(CACHE_CONTROL, "no-cache")], Html(rendered)) }),
        )
        .route(
            "/api/docs.md",
            get(|| async {
                (
                    [
                        (CONTENT_TYPE, "text/markdown; charset=utf-8"),
                        (CACHE_CONTROL, "no-cache"),
                    ],
                    REFERENCE,
                )
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered_reference_preserves_api_paths_and_navigation() {
        let html = page("abc123");
        assert!(html.contains("Build abc123"));
        // Braced parameters at the end of a heading can be parsed as attributes.
        for path in [
            "/api/entries/{id}",
            "/api/english/{id}",
            "/api/imports/{id}/retry",
        ] {
            assert!(html.contains(&format!("{path}</code></h3>")), "{path}");
        }
        for link in html.split("href=\"#").skip(1) {
            let target = link.split('"').next().unwrap();
            assert_eq!(
                html.matches(&format!("id=\"{target}\"")).count(),
                1,
                "{target}"
            );
        }
        for example in REFERENCE.split("```json\n").skip(1) {
            let (body, _) = example.split_once("```").unwrap();
            serde_json::from_str::<serde_json::Value>(body).unwrap();
        }
    }
}
