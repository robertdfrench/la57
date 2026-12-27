use super::{Screen, Study, badges, card, level_up, sentence_diff, shortcuts::Shortcut, tr};
use crate::course::Store;
use anyhow::{Context, Result};
use axum::{
    Form, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    prelude::*,
};
use serde::Deserialize;
use std::{fmt::Write, net::Ipv4Addr, time::Duration};

use tokio::sync::{mpsc, oneshot};

struct Session {
    study: Study,
    // All tabs share one learner. Only the currently displayed turn may act.
    turn: String,
}

struct PageRequest {
    form: Option<Submission>,
    view: View,
    reply: oneshot::Sender<Response>,
}
#[derive(Clone, Copy, PartialEq)]
enum View {
    Document,
    Fragment,
}

type Requests = mpsc::Sender<PageRequest>;

#[derive(Deserialize)]
struct Submission {
    turn: String,
    action: String,
    #[serde(default)]
    answer: String,
}

pub fn run(store: Store, port: u16) -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(serve(store, port))
}

async fn serve(store: Store, port: u16) -> Result<()> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .with_context(|| format!("binding local web server on port {port}"))?;
    let address = listener.local_addr()?;
    let mut study = Study::new(store);
    study.begin()?;
    study.expand_saved();
    let mut session = Session {
        study,
        turn: new_turn(),
    };
    let (requests, mut incoming) = mpsc::channel::<PageRequest>(8);
    let router = Router::new()
        .route("/", get(page))
        .route("/study", post(action))
        .route("/study/view", get(fragment).post(update))
        .route("/style.css", get(stylesheet))
        .route(
            "/keys.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("web.js"),
                )
            }),
        )
        .route("/landmarks/{level}", get(landmark))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(middleware::from_fn_with_state(
            address.port(),
            local_request,
        ))
        .with_state(requests);
    println!("Study at http://{address}/  (Ctrl+C to stop)");
    let server = axum::serve(listener, router).into_future();
    tokio::pin!(server);
    let mut clock = tokio::time::interval(Duration::from_millis(900));
    let stop = tokio::signal::ctrl_c();
    tokio::pin!(stop);
    loop {
        tokio::select! {
            result = &mut server => return Ok(result?),
            result = &mut stop => { result?; return Ok(()); }
            Some(request) = incoming.recv() => {
                let response = match request.form {
                    Some(form) => match submit(&mut session, form)? {
                        StatusCode::OK if request.view == View::Document => Redirect::to("/").into_response(),
                        StatusCode::OK => Html(render(&session.study, &session.turn, request.view)).into_response(),
                        error => error.into_response(),
                    },
                    None => Html(render(&session.study, &session.turn, request.view)).into_response(),
                };
                let _ = request.reply.send(response);
            }
            _ = clock.tick() => {
                let app = &mut session.study;
                let context = |s: &Study| (s.pending.is_some(), s.current, std::mem::discriminant(&s.screen));
                let before = context(app);
                app.tick()?;
                if before != context(app) {
                    session.turn = new_turn();
                }
            }
        }
    }
}

async fn landmark(Path(level): Path<usize>) -> Response {
    match level
        .checked_sub(1)
        .and_then(|i| super::masthead::BANNERS.get(i))
    {
        Some(png) => ([(header::CONTENT_TYPE, "image/png")], *png).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn stylesheet() -> impl IntoResponse {
    let mut css = include_str!("web.css").to_owned();
    for color in card::PALETTE {
        writeln!(
            css,
            ".study:has(.face[data-color='{color}']) {{ --card-paper: {color}; }}"
        )
        .unwrap();
    }
    writeln!(css, ":root {{ --card-ink: {}; }}", card::INK).unwrap();
    for color in [card::DIRECTION, card::ERROR, card::DEBUG_NOTICE] {
        writeln!(css, ".face [data-ink='{color}'] {{ color: {color}; }}").unwrap();
    }
    ([(header::CONTENT_TYPE, "text/css")], css)
}

async fn local_request(State(port): State<u16>, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.parse::<axum::http::uri::Authority>().ok());
    if !host.is_some_and(|h| {
        matches!(h.host(), "127.0.0.1" | "localhost") && h.port_u16().unwrap_or(80) == port
    }) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    res.headers_mut().insert(header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'".parse().unwrap());
    res
}

fn new_turn() -> String {
    format!("{:032x}", rand::random::<u128>())
}

async fn page(State(requests): State<Requests>) -> Response {
    request_page(requests, None, View::Document).await
}

async fn action(State(requests): State<Requests>, Form(form): Form<Submission>) -> Response {
    request_page(requests, Some(form), View::Document).await
}

async fn fragment(State(requests): State<Requests>) -> Response {
    request_page(requests, None, View::Fragment).await
}

async fn update(State(requests): State<Requests>, Form(form): Form<Submission>) -> Response {
    request_page(requests, Some(form), View::Fragment).await
}

async fn request_page(requests: Requests, form: Option<Submission>, view: View) -> Response {
    let (reply, result) = oneshot::channel();
    if requests
        .send(PageRequest { form, view, reply })
        .await
        .is_ok()
        && let Ok(response) = result.await
    {
        return response;
    }
    StatusCode::SERVICE_UNAVAILABLE.into_response()
}

fn submit(session: &mut Session, form: Submission) -> Result<StatusCode> {
    if form.turn != session.turn {
        return Ok(StatusCode::OK);
    }
    let study = &mut session.study;
    let saving =
        form.action == "save-draft" && matches!(study.screen, Screen::Writing) && study.editable();
    let action = actions(study).into_iter().find(|s| s.key == form.action);
    if !saving && action.is_none() {
        return Ok(StatusCode::BAD_REQUEST);
    }
    if study.editable() {
        let multiline = study.multiline();
        study.input = form.answer.replace("\r\n", "\n").replace('\r', "\n");
        study
            .input
            .retain(|c| !c.is_control() || (multiline && c == '\n'));
        study.cursor = study.input.len();
    } else if study.attempt.is_none() && !study.review_choices().is_empty() {
        if !form.answer.is_empty() && !study.review_choices().contains(&form.answer) {
            return Ok(StatusCode::BAD_REQUEST);
        }
        study.input = form.answer;
        study.cursor = study.input.len();
    }
    if let Some(action) = action {
        study.key(action.event)?;
    } else {
        study.save_draft()?;
        study.custom_notice = Some(
            tr(
                study.store.course.in_mexico(),
                "Draft saved.",
                "Se guardó el borrador.",
            )
            .into(),
        );
    }
    session.turn = new_turn();
    Ok(StatusCode::OK)
}

fn actions(study: &Study) -> Vec<Shortcut> {
    if let Screen::LevelUp(level) = study.screen {
        return vec![Shortcut {
            key: "Enter",
            label: tr(
                level >= crate::course::FRONTERA_LEVEL,
                "Continue",
                "Continuar",
            ),
            event: KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            available: true,
        }];
    }
    study
        .shortcuts()
        .into_iter()
        .filter(|s| {
            s.available
                && matches!(
                    s.event.code,
                    KeyCode::Enter | KeyCode::Esc | KeyCode::F(_) | KeyCode::Char('a' | 'd' | 'r')
                )
        })
        .collect()
}

// All course text, tutor replies, and learner input are plain text.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn lines(html: &mut String, rows: &[Line]) {
    for row in rows {
        html.push_str("<div class='line'>");
        for span in &row.spans {
            let style = row.style.patch(span.style);
            let bold = style.add_modifier.contains(Modifier::BOLD);
            let underline = style.add_modifier.contains(Modifier::UNDERLINED);
            let class = match (style.fg, style.bg) {
                (_, Some(sentence_diff::MISTAKE)) => "miss",
                (_, Some(sentence_diff::CORRECTION)) => "correction",
                (Some(Color::Blue), _) => "blue",
                (Some(Color::White), _) => "white",
                (Some(Color::Green), _) => "green",
                (Some(Color::Red), _) => "red",
                (Some(Color::Black), Some(_)) => "selected-choice",
                _ => "",
            };
            if let Some(color @ Color::Rgb(..)) = style.fg {
                write!(html, "<span class='{class}' data-ink='{color}'>").unwrap();
            } else {
                write!(html, "<span class='{class}'>").unwrap();
            }
            if bold {
                html.push_str("<strong>");
            }
            if underline {
                html.push_str("<u>");
            }
            html.push_str(&escape(&span.content));
            if underline {
                html.push_str("</u>");
            }
            if bold {
                html.push_str("</strong>");
            }
            html.push_str("</span>");
        }
        html.push_str("</div>");
    }
}

fn action_button(html: &mut String, action: &str, binding: &str, label: &str, attrs: &str) {
    write!(html, "<button name='action' value='{action}' data-key='{binding}' {attrs}><kbd>{binding}</kbd> {label}</button>").unwrap();
}

fn response_lines(html: &mut String, rows: &[Line]) {
    if !rows.is_empty() {
        html.push_str("<div class='response'>");
        lines(html, rows);
        html.push_str("</div>");
    }
}

fn answer_prompt(html: &mut String, study: &Study, label: &str) {
    let input = escape(&study.input);
    let state = if study.editable() {
        "required"
    } else {
        "readonly"
    };
    html.push_str(
        "<div class='command-prompt'><label for='answer' aria-hidden='true'>&gt;</label>",
    );
    if study.multiline() {
        writeln!(
            html,
            "<textarea id='answer' name='answer' aria-label='{label}' rows='2' {state}>"
        )
        .unwrap();
        write!(html, "{input}</textarea>").unwrap();
    } else {
        write!(html, "<input id='answer' name='answer' aria-label='{label}' value='{input}' autocomplete='off' {state}>").unwrap();
    }
    html.push_str("</div>");
}

fn render(study: &Study, turn: &str, view: View) -> String {
    let course = &study.store.course;
    let level = match study.screen {
        Screen::LevelUp(level) => level,
        _ => course.level(),
    };
    let mx = level >= crate::course::FRONTERA_LEVEL;
    let lang = tr(mx, "en", "es-MX");
    let subject = tr(mx, "Mexican Spanish", "Español de México");
    let busy = study.pending.is_some();
    let waiting = matches!(study.screen, Screen::Review) && study.current.is_none();
    let poll = busy || waiting;
    let (stop, _) = level_up::banner(level);
    let stops = crate::course::ROUTE_KM.len();
    let mut html = String::new();
    if view == View::Document {
        let fallback = if poll {
            "<noscript><meta http-equiv='refresh' content='2'></noscript>"
        } else {
            ""
        };
        write!(html, "<!doctype html><html lang='{lang}'><head><meta charset='utf-8'><meta name='viewport' content='width=device-width, initial-scale=1'>{fallback}<title>{subject} · La 57</title><link rel='stylesheet' href='/style.css'><script defer src='/keys.js'></script></head><body>").unwrap();
    }
    write!(html, "<main lang='{lang}' data-poll='{poll}'><header><b class='brand'>La 57</b><span>{subject}</span></header><section class='route'><img class='landmark' src='/landmarks/{level}' alt=''><div class='location'><div class='eyebrow'>{} {level:02} / {stops}</div><h1>{stop}</h1>",
        tr(mx, "Route stop", "Parada")
    ).unwrap();
    if course.mode == crate::course::StudyMode::Route && !matches!(study.screen, Screen::LevelUp(_))
    {
        write!(
            html,
            "<div class='next-stop'>{}</div>",
            escape(&course.route_goal())
        )
        .unwrap();
    } else if level < stops {
        write!(
            html,
            "<div class='next-stop'>{} → {}</div>",
            tr(mx, "Next", "Siguiente"),
            level_up::banner(level + 1).0
        )
        .unwrap();
    }
    let health = (course.points.health_percent() * 10.0).trunc() / 10.0;
    write!(html, "</div></section><div class='stats'><div><span>{}</span> <b>{health:.1}%</b><meter aria-hidden='true' min='0' max='100' value='{health}'></meter></div><div><span>{}</span> <b>{:.1} km</b></div></div><form method='post' action='/study'><input type='hidden' name='turn' value='{turn}'><div class='workspace'><div class='study'><div class='study-intro'>",
        tr(mx, "Health", "Salud"), tr(mx, "Progress", "Avance"), course.progress_km()).unwrap();
    let answer_label = tr(mx, "Your answer", "Tu respuesta");
    let choices = study.review_choices();
    let choosing = !busy && study.attempt.is_none() && !choices.is_empty();
    let mut prompt = String::new();
    let mut feedback = String::new();
    if matches!(study.screen, Screen::LevelUp(_)) {
        write!(
            html,
            "<section class='face arrival'><h2>{} {level}</h2><strong>{stop}</strong><pre aria-hidden='true'>{}</pre></section>",
            tr(mx, "Level", "Nivel"),
            escape(level_up::banner(level).1.trim_end())
        )
        .unwrap();
    } else {
        let view = study.card_view(76, false, choosing || choices.is_empty());
        write!(
            html,
            "<section class='face' data-color='{}'><h2>{}</h2>",
            view.color,
            escape(&view.title)
        )
        .unwrap();
        lines(&mut html, &view.face);
        html.push_str("</section>");
        if let Some(row) = view.answer_row {
            let (before, after) = view.response.split_at(row);
            let mut label = answer_label.to_owned();
            if matches!(study.screen, Screen::Writing | Screen::CardFeedback { .. })
                && let Some((caption, history)) = before.split_last()
            {
                response_lines(&mut html, history);
                label = escape(&caption.to_string());
                write!(prompt, "<label for='answer'>{label}</label>").unwrap();
            } else {
                response_lines(&mut html, before);
            }
            answer_prompt(&mut prompt, study, &label);
            response_lines(&mut feedback, after);
        } else {
            response_lines(&mut html, &view.response);
        }
    }
    write!(
        html,
        "</div><div class='study-input'>{prompt}</div><div class='study-result'>{feedback}"
    )
    .unwrap();
    if choosing {
        write!(html, "<fieldset><legend>{answer_label}</legend>").unwrap();
        for (index, choice) in choices.iter().enumerate() {
            let checked = if study.input == *choice {
                " checked"
            } else {
                ""
            };
            let text = escape(choice);
            let number = index + 1;
            write!(html, "<label class='choice'><input type='radio' name='answer' value='{text}'{checked} required><kbd>{number}</kbd> {text}</label>").unwrap();
        }
        html.push_str("</fieldset>");
    }
    let buttons = actions(study);
    let is_primary = |s: &Shortcut| matches!(s.event.code, KeyCode::Enter | KeyCode::Esc);
    html.push_str("<div class='buttons primary-actions'>");
    for s in buttons.iter().filter(|s| is_primary(s)) {
        let (binding, attrs) = if s.event.code == KeyCode::Enter {
            (
                if study.editable() && study.multiline() {
                    "Ctrl+Enter"
                } else {
                    "Enter"
                },
                "class='primary'",
            )
        } else {
            ("Esc", "formnovalidate")
        };
        action_button(&mut html, s.key, binding, s.label, attrs);
    }
    if matches!(study.screen, Screen::Writing) && study.editable() {
        action_button(
            &mut html,
            "save-draft",
            "Ctrl+S",
            tr(mx, "Save draft", "Guardar borrador"),
            "",
        );
    }
    html.push_str("</div></div></div><aside><h2 class='eyebrow'>");
    html.push_str(tr(mx, "Route badges", "Insignias de ruta"));
    html.push_str("</h2><div class='badges' role='img' aria-label='");
    for n in 1..=level {
        if n > 1 {
            html.push_str(", ");
        }
        html.push_str(&escape(level_up::banner(n).0));
    }
    html.push_str("'>");
    lines(&mut html, &badges::earned(level));
    html.push_str("</div></aside></div>");
    let mut commands = buttons.iter().filter(|s| !is_primary(s)).peekable();
    if commands.peek().is_some() {
        write!(
            html,
            "<footer><h2 class='eyebrow'>{}</h2><div class='buttons'>",
            tr(mx, "Commands", "Comandos")
        )
        .unwrap();
        for s in commands {
            action_button(&mut html, s.key, s.key, s.label, "formnovalidate");
        }
        html.push_str("</div></footer>");
    } else {
        html.push_str("<footer hidden></footer>");
    }
    html.push_str("<div class='background-status'>");
    if busy || waiting || study.expansion_error.is_some() {
        write!(
            html,
            "<p role='status'>{}</p>",
            escape(&study.background_status())
        )
        .unwrap();
    }
    html.push_str("</div></form></main>");
    if view == View::Document {
        html.push_str("<p id='connection-error' role='alert' hidden></p></body></html>");
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_reviews_keep_the_answer_field_above_the_grade() {
        for (answer, grade) in [("apple", "Correct"), ("<pear>", "Incorrect")] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("progress.json");
            let mut study = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
            study.current = Some(0);
            let exercise = &mut study.store.course.active[0].exercise;
            exercise.kind = crate::course::Kind::Meaning;
            exercise.prompt = "manzana".into();
            exercise.answers = vec!["apple".into()];
            exercise.choices.clear();
            let mut session = Session {
                study,
                turn: new_turn(),
            };
            let form = Submission {
                turn: session.turn.clone(),
                action: "Enter".into(),
                answer: answer.into(),
            };
            submit(&mut session, form).unwrap();
            let page = render(&session.study, &session.turn, View::Fragment);
            let color = card::exercise_color(&session.study.store.course.active[0].exercise);
            assert!(page.contains(&format!("class='face' data-color='{color}'")));
            let (field, feedback) = page.split_once("<div class='study-result'>").unwrap();
            assert!(field.contains(&format!(
                "value='{}' autocomplete='off' readonly",
                escape(answer)
            )));
            assert!(feedback.contains(&format!(">{grade}</span>")));
            assert!(!feedback.contains("id='answer'"));
        }
    }

    #[test]
    fn choice_forms_grade_once_and_share_progress_with_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut study = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        study.current = Some(0);
        let exercise = &mut study.store.course.active[0].exercise;
        exercise.kind = crate::course::Kind::MultipleChoice;
        exercise.prompt = "¿Qué signo significa «menor que»?".into();
        exercise.choices = ["<", ">", "=", "+"].map(String::from).into();
        exercise.answers = vec!["<".into()];
        study.store.save().unwrap();
        let mut session = Session {
            study,
            turn: new_turn(),
        };
        let page = render(&session.study, &session.turn, View::Fragment);
        assert!(page.starts_with("<main lang='en' data-poll='false'>"));
        let document = render(&session.study, &session.turn, View::Document);
        assert!(document.contains(&page));
        assert!(document.contains("<title>Mexican Spanish · La 57</title>"));
        assert_eq!(page.matches("type='radio'").count(), 4);
        assert!(page.contains("value='&lt;'"));
        let turn = session.turn.clone();
        let form = |answer: &str| Submission {
            turn: turn.clone(),
            action: "Enter".into(),
            answer: answer.into(),
        };
        assert_eq!(
            submit(&mut session, form("5")).unwrap(),
            StatusCode::BAD_REQUEST
        );
        submit(&mut session, form("<")).unwrap();
        submit(&mut session, form("<")).unwrap();
        assert!(session.study.attempt.as_ref().unwrap().right);
        assert!(
            render(&session.study, &session.turn, View::Fragment).contains("</kbd> Next</button>")
        );
        drop(session);
        let reopened = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert!(
            reopened
                .course
                .active
                .iter()
                .any(|entry| entry.exercise.prompt.contains("menor que")
                    && entry.review.correct == 1)
        );
    }

    #[test]
    fn badge_stack_and_language_follow_the_displayed_route_stop() {
        let dir = tempfile::tempdir().unwrap();
        let mut study =
            Study::new(Store::open_at(&dir.path().join("progress.json"), &[], &[], &[]).unwrap());
        study.store.course.earned_km = 2322;
        // A single answer can earn multiple stops. Reveal them in order.
        study.screen = Screen::LevelUp(5);
        let page = render(&study, "test", View::Document);
        assert!(page.contains("<h1>Laredo</h1>"));
        assert!(page.contains("Route badges") && page.contains(" US-LRD "));
        assert!(!page.contains(" MX-MTY "));
        study.screen = Screen::LevelUp(7);
        let page = render(&study, "test", View::Document);
        assert!(page.contains("lang='es-MX'") && page.contains("Insignias de ruta"));
        let stack = page
            .split_once("class='badges'")
            .unwrap()
            .1
            .split_once("</aside>")
            .unwrap()
            .0;
        assert!(stack.contains(">Frontera</span>"));
        assert!(stack.contains("class='green'>╭──") && stack.contains(" MX-MTY "));
    }

    #[test]
    fn browser_writing_draft_reopens_with_multiline_text_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let mut study = open();
        study.screen = Screen::Writing;
        study.prompt = "Describe tu viaje.".into();
        let mut session = Session {
            study,
            turn: new_turn(),
        };
        let form = Submission {
            turn: session.turn.clone(),
            action: "save-draft".into(),
            answer: "Llegué a México.\r\n¿Qué sigue?".into(),
        };
        submit(&mut session, form).unwrap();
        drop(session);
        let mut reopened = open();
        reopened.begin().unwrap();
        assert!(matches!(reopened.screen, Screen::Writing));
        assert_eq!(reopened.input, "Llegué a México.\n¿Qué sigue?");
        let page = render(&reopened, "test", View::Document);
        assert!(page.contains(&format!("class='face' data-color='{}'", card::WRITING)));
        assert!(page.contains("Llegué a México.\n¿Qué sigue?</textarea>"));
        assert!(!page.contains("http-equiv='refresh'"));
    }
}
