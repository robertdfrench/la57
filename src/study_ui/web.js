const main = document.querySelector("main");
const form = main.querySelector("form");
const turn = form.elements.turn;
const connectionError = document.querySelector("#connection-error");
let submitting = false;
let pollTimer;
let pendingPoll;

function focusAnswer() {
  if (matchMedia("(hover: hover) and (pointer: fine)").matches) {
    const target = form.querySelector("#answer:read-write") || form.querySelector("input:checked")
      || form.querySelector("input[type=radio]") || form.querySelector(".primary");
    target?.focus({ preventScroll: true });
  }
}

function redraw(markup) {
  const template = document.createElement("template");
  template.innerHTML = markup;
  const next = template.content.querySelector("main");
  const nextTurn = next.querySelector("[name=turn]").value;
  const changedTurn = turn.value !== nextTurn;

  const field = form.querySelector("#answer");
  const locked = next.querySelector("#answer[readonly]");
  const keepField = locked && field?.tagName === locked.tagName && field.ariaLabel === locked.ariaLabel;
  // When commands disappear, leave enough scroll room to keep the prompt in place.
  main.style.minHeight = keepField && scrollY ? (scrollY + document.documentElement.clientHeight) + "px" : "";

  // Keep the road, badges, controls and scroll position when their contents match.
  for (const selector of ["header", ".route", ".stats", ".study-intro", ".study-input", ".study-result", "aside", "footer", ".background-status"]) {
    const current = main.querySelector(selector);
    const updated = next.querySelector(selector);
    if (selector === ".study-input" && keepField) {
      field.readOnly = true;
      field.required = false;
      if (field.value !== locked.value) field.value = locked.value;
      continue;
    }
    if ((changedTurn && (selector === ".study-input" || selector === ".study-result")) || !current.isEqualNode(updated)) {
      current.replaceWith(updated);
    }
  }
  turn.value = nextTurn;
  main.dataset.poll = next.dataset.poll;
  if (main.lang !== next.lang) {
    main.lang = document.documentElement.lang = next.lang;
    document.title = main.querySelector("header span").textContent + " · La 57";
  }
  if (changedTurn) {
    if (!keepField || document.activeElement !== field) focusAnswer();
    const face = form.querySelector(".face");
    if (!keepField && face.getBoundingClientRect().bottom <= 0) face.scrollIntoView({ block: "start" });
  }
}

function reportError(polling) {
  const mx = main.lang === "es-MX";
  connectionError.textContent = polling
    ? (mx ? "No se pudo actualizar la pantalla. Reintentando…" : "Couldn’t update the screen. Retrying…")
    : (mx ? "No se pudo confirmar la acción. Vuelve a intentarlo." : "Couldn’t confirm the action. Try again.");
  connectionError.hidden = false;
}

async function fetchView(options) {
  const response = await fetch("/study/view", options);
  if (!response.ok) throw new Error(String(response.status));
  return response.text();
}

function schedulePoll() {
  clearTimeout(pollTimer);
  if (main.dataset.poll === "true") pollTimer = setTimeout(poll, 2000);
}

async function poll() {
  const controller = new AbortController();
  pendingPoll = controller;
  try {
    const markup = await fetchView({ signal: controller.signal });
    if (!controller.signal.aborted) {
      redraw(markup);
      connectionError.hidden = true;
    }
  } catch {
    if (!controller.signal.aborted) reportError(true);
  } finally {
    pendingPoll = undefined;
    if (!controller.signal.aborted) schedulePoll();
  }
}

form.addEventListener("submit", async event => {
  event.preventDefault();
  if (submitting || !event.submitter) return;
  submitting = true;
  clearTimeout(pollTimer);
  pendingPoll?.abort();
  try {
    const body = new URLSearchParams(new FormData(form, event.submitter));
    redraw(await fetchView({ method: "POST", body }));
    connectionError.hidden = true;
  } catch {
    reportError(false);
  } finally {
    submitting = false;
    schedulePoll();
  }
});

document.addEventListener("keydown", event => {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229 ||
      event.altKey || event.metaKey || event.shiftKey) return;
  const key = event.key.toLowerCase();
  if (key === "enter" && !event.ctrlKey) {
    if (event.target instanceof HTMLTextAreaElement && !event.target.readOnly) return;
    if (event.target instanceof HTMLButtonElement) {
      event.preventDefault();
      if (!event.repeat) event.target.click();
      return;
    }
  }
  const typing = event.target.id === "answer" && !event.target.readOnly;
  if (!event.ctrlKey && !typing && /^[1-4]$/.test(key)) {
    const choice = form.querySelectorAll("input[type=radio]")[Number(key) - 1];
    if (choice) {
      event.preventDefault();
      choice.click();
      choice.focus();
    }
    return;
  }
  if (typing && !event.ctrlKey && key.length === 1) return;
  const binding = (event.ctrlKey ? "ctrl+" : "") + (key === "escape" ? "esc" : key);
  const button = Array.from(form.querySelectorAll("[data-key]"))
    .find(button => button.dataset.key.toLowerCase() === binding);
  if (button) {
    event.preventDefault();
    if (!event.repeat) button.click();
  }
});

focusAnswer();
schedulePoll();
