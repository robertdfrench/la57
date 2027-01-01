const study = await import('./learning.js' + new URL(import.meta.url).search)
const reviewCards = await import('./ambiguous.js' + new URL(import.meta.url).search)
const $ = (sel) => document.querySelector(sel)
const esc = (s) =>
  String(s ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
const icon = (name) =>
  '<svg aria-hidden="true" class="icon"><use href="/icons.svg#' + name + '"></use></svg>'
document
  .querySelectorAll('[data-icon]')
  .forEach((el) => el.insertAdjacentHTML('afterbegin', icon(el.dataset.icon)))
const kinds = {
  document: ['Documents', 'Document', 'files'],
  sentence: ['Sentences', 'Sentence', 'message-square-text'],
  expression: ['Expressions', 'Expression', 'quote'],
  form: ['Conjugations', 'Conjugation', 'braces'],
  word: ['Words', 'Word', 'type'],
  verb: ['Verbs', 'Verb', 'braces'],
  grammar: ['Grammar', 'Grammar', 'book-open'],
  english: ['American English', 'American English', 'languages'],
}
const kindOf = (item) => (item.kind === 'form' ? 'verb' : item.kind)
const title = (item) => item.label || kinds[kindOf(item)][1]
const color = (item) =>
  ({ Pronoun: 'pronoun', Article: 'article', Adjective: 'adjective' })[item.label] || kindOf(item)
const tag = (item) => '<span class="tag ' + color(item) + '">' + esc(title(item)) + '</span>'
const short = (item) =>
  (item.role === 'grammar' && item.note) ||
  item.meaning ||
  (item.kind === 'form' ? 'Form of ' + item.sense : '')
const expanded = new Set(['sentence', 'expression'])
let page,
  path = [],
  tree = false,
  libraryRequest = 0,
  detailRequest = 0,
  codex = false,
  timer
async function api(url, body, signal) {
  const r = await fetch(
    '/api/' + url,
    body
      ? {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
          signal,
        }
      : {},
  )
  if (!r.ok) throw new Error(await r.text())
  return r.json()
}
function toast(msg) {
  $('#toast').textContent = msg
  $('#toast').classList.add('show')
  clearTimeout(timer)
  timer = setTimeout(() => $('#toast').classList.remove('show'), 3200)
}
const search = (q = '', kind = '', offset = 0, limit = 40) =>
  kind === 'english'
    ? api('english?' + new URLSearchParams({ q, offset, limit, ...study.query() })).then(
        ({ items, counts }) => ({
          items: items.map(englishItem),
          counts,
        }),
      )
    : api('library?' + new URLSearchParams({ q, kind, offset, limit, ...study.query() }))
// English prompts have a separate ID space. Keep both languages in one breadcrumb trail.
const routeId = (id) => (/^en-[1-9]\d*$/.test(id) ? id : Number(id))
const englishItem = (item) => ({ ...item, id: 'en-' + item.id })
const get = async (id) =>
  String(id).startsWith('en-')
    ? englishItem(await api('english/' + id.slice(3)))
    : api('entries/' + id)
const mobile = (on) => document.body.classList.toggle('browse', on)
$('#menu').onclick = () => mobile(true)
$('#hide').onclick = $('#shade').onclick = () => mobile(false)
function links(items, results) {
  return items
    .map(
      (
        item,
      ) => `<a href="#${item.match?.id ?? item.id}" data-root="${item.id}" class="sideLink" title="${esc(item.text)}">
   <span>${esc(item.text)}</span>${results ? '<small>' + esc(title(item) + (item.match ? ' · ' + item.match.text : '')) + '</small>' : ''}</a>`,
    )
    .join('')
}
function highlight() {
  document
    .querySelectorAll('.sideLink')
    .forEach((a) => a.classList.toggle('active', routeId(a.dataset.root) === page?.id))
}
async function library(preserve = false) {
  const serial = ++libraryRequest
  const q = $('#search').value.trim()
  const flagged = study.query().flagged
  const sidebar = $('#library')
  const position = sidebar.scrollTop
  const shown = (selector) =>
    preserve ? Math.max(40, sidebar.querySelectorAll(selector).length) : 40
  const limits = Object.fromEntries(
    Object.keys(kinds).map((k) => [k, shown('.' + k + ' .sideLink')]),
  )
  const [{ items, counts }, english] = await Promise.all([
    search(q, '', 0, shown(':scope > .sideLink:not([data-root^="en-"])')),
    flagged ? { items: [], counts: { english: 0 } } : search(q, 'english', 0, 1),
  ])
  counts.english = english.counts.english
  const total = Object.values(counts).reduce((a, b) => a + b, 0)
  if (serial !== libraryRequest) return
  $('#status').innerHTML =
    icon('database') +
    total.toLocaleString() +
    (q ? ' matches' : ' entries') +
    '<span class="dot"></span>Local'
  if (q || flagged) {
    sidebar.innerHTML = total
      ? links([...english.items, ...items], true)
      : '<p class="muted">No matching entries</p>'
    if (total > items.length + counts.english)
      more(sidebar, q, '', items.length, total - counts.english)
  } else {
    sidebar.innerHTML = Object.entries(kinds)
      .filter(([k]) => k !== 'form' || study.query().show_forms)
      .map(
        ([k, [name, , sym]]) => `<section class="folder ${k}">
      <button aria-expanded="${expanded.has(k)}" data-group="${k}">${icon(sym)}${name}<small>${counts[k] || 0}</small>${icon('chevron-right')}</button>
      <div class="sub"></div></section>`,
      )
      .join('')
    const draws = []
    for (const b of sidebar.querySelectorAll('[data-group]')) {
      const k = b.dataset.group
      const draw = async () => {
        b.setAttribute('aria-expanded', expanded.has(k))
        const list = b.nextElementSibling
        if (!expanded.has(k) || list.innerHTML) return
        const { items } = await search('', k, 0, limits[k])
        if (k === 'sentence') items.sort((a, b) => a.id - b.id)
        list.innerHTML = items.length ? links(items, false) : '<small>Nothing here yet</small>'
        if (counts[k] > items.length) more(list, '', k, items.length, counts[k])
        highlight()
      }
      b.onclick = () => {
        if (expanded.has(k)) expanded.delete(k)
        else expanded.add(k)
        draw().catch((e) => toast(e.message))
      }
      draws.push(draw())
    }
    await Promise.all(draws)
  }
  if (preserve && serial === libraryRequest) sidebar.scrollTop = position
  highlight()
}
function more(parent, q, k, n, total) {
  const b = document.createElement('button')
  b.className = 'more'
  b.textContent = 'Show more'
  parent.append(b)
  b.onclick = async () => {
    b.disabled = true
    try {
      const { items } = await search(q, k, n)
      b.insertAdjacentHTML('beforebegin', links(items, !!q))
      n += items.length
      if (n >= total) b.remove()
      highlight()
    } catch (e) {
      toast(e.message)
    } finally {
      b.disabled = false
    }
  }
}
let typing
$('#search').oninput = () => {
  clearTimeout(typing)
  typing = setTimeout(() => library().catch((e) => toast(e.message)), 120)
}
document.addEventListener('keydown', (e) => {
  if ($('dialog[open]') || !$('#repaso').hidden) return
  if (e.key === 'Escape') {
    mobile(false)
    $('#search').blur()
  }
  if (e.key === '/' && e.target.tagName !== 'INPUT') {
    e.preventDefault()
    mobile(true)
    $('#search').focus()
  }
  if (e.key === 'Enter' && e.target === $('#search')) $('#library a')?.click()
})

const href = (id, trail = path) =>
  '#' + (trail.includes(id) ? trail.slice(0, trail.indexOf(id) + 1) : trail.concat(id)).join('/')
const row = (item, i, numbered) => `<a class="row" href="${href(item.id)}">
  ${numbered ? '<span class="num">' + String(i + 1).padStart(2, '0') + '</span>' : icon(kinds[kindOf(item)][2])}
  <strong>${esc(item.text)}</strong>${tag(item)}
  <span class="meaning">${esc(short(item))}</span>${icon('chevron-right')}</a>`
function section(title, items, numbered = false) {
  if (!items.length) return ''
  return `<section class="block"><div class="bar"><h2>${title}</h2><span class="count">${items.length}</span>
    ${numbered ? '<div class="view"><button data-view="list" aria-pressed="' + !tree + '">' + icon('list') + 'List</button><button data-view="tree" aria-pressed="' + tree + '">' + icon('list-tree') + 'Tree</button></div>' : ''}</div>
    <div class="rows ${numbered ? 'parts' : 'related'}">${numbered && tree ? branches(items) : items.map((item, i) => row(item, i, numbered)).join('')}</div></section>`
}
function branches(items, trail = path) {
  return (
    '<ul>' +
    items
      .map(
        (
          item,
        ) => `<li><div class="branch"><button class="iconBtn" data-expand="${item.id}" aria-expanded="false" aria-label="Expand ${esc(item.text)}">${icon('chevron-right')}</button>
  <a href="${href(item.id, trail)}"><b>${esc(item.text)}</b>${tag(item)}<span class="meaning">${esc(short(item))}</span></a></div></li>`,
      )
      .join('') +
    '</ul>'
  )
}
async function expand(button) {
  const li = button.closest('li')
  const open = button.getAttribute('aria-expanded') === 'true'
  button.setAttribute('aria-expanded', !open)
  if (li.children.length > 1) {
    li.lastElementChild.hidden = open
    return
  }
  button.disabled = true
  try {
    const item = await get(button.dataset.expand)
    const children = item.children.filter((child) => child.role !== 'alternative')
    if (children.length)
      li.insertAdjacentHTML(
        'beforeend',
        branches(children, button.nextElementSibling.hash.slice(1).split('/').map(routeId)),
      )
    else {
      button.replaceWith(
        Object.assign(document.createElement('span'), { className: 'leaf', textContent: '•' }),
      )
    }
  } finally {
    button.disabled = false
  }
}

const persons = ['yo', 'tú', 'él / ella / usted', 'nosotros', 'ellos / ellas / ustedes']
const paradigms = [
  {
    name: 'Indicative',
    persons,
    columns: [
      ['Present', 'Present indicative'],
      ['Preterite', 'Preterite'],
      ['Imperfect', 'Imperfect indicative'],
      ['Conditional', 'Conditional'],
      ['Future', 'Future indicative'],
    ],
  },
  {
    name: 'Subjunctive',
    persons,
    columns: [
      ['Present', 'Present subjunctive'],
      ['Imperfect', 'Imperfect subjunctive (ra)', 'Imperfect subjunctive (se)'],
      ['Future', 'Future subjunctive'],
    ],
  },
  {
    name: 'Imperative',
    persons: ['tú', 'usted', 'nosotros', 'ustedes'],
    columns: [
      ['Affirmative', 'Affirmative imperative'],
      ['Negative', 'Negative imperative'],
    ],
  },
]

// Follow an inflection from a sentence, a search, or a table without opening
// a separate form page. Its own ID still identifies every matching cell.
async function entryPage(item) {
  if (item.learning?.family) return { ...(await get(item.learning.family)), selected: item }
  if (item.kind !== 'form') return item
  const verb = item.children.find((child) => child.role === 'base' && child.kind === 'verb')
  return { ...(await get(verb.id)), selected: item }
}

function formLink(slot) {
  const active = slot.id === page.selected?.id
  const url = href(active ? page.id : slot.id, path.slice(0, -1))
  return `<a class="inflection" href="${url}" data-form="${slot.id}" lang="es-MX" ${active ? 'aria-current="true"' : ''}>${esc(slot.text)}${slot.review ? '<sup title="Unconfirmed by esMorph" aria-label="Needs review">*</sup>' : ''}</a>`
}

function participles(item) {
  if (item.kind !== 'verb') return ''
  const labels = [
    ['Gerund', 'Present participle'],
    ['Past participle', 'Past participle'],
  ]
  return (
    '<dl class="participles">' +
    labels
      .map(([person, label]) => {
        const slot = item.slots.find((s) => s.tense === 'Nonfinite' && s.person === person)
        return `<div><dt>${label}</dt><dd>${slot ? formLink(slot) : '—'}</dd></div>`
      })
      .join('') +
    '</dl>'
  )
}

function slots(item) {
  if (item.kind !== 'verb') return ''
  const byTense = Object.groupBy(item.slots, (s) => s.tense)
  return paradigms
    .map(({ name, persons, columns }) => {
      const heading = columns.map(([label]) => `<th scope="col">${label}</th>`).join('')
      const rows = persons
        .map((person) => {
          const cells = columns
            .map(([, ...tenses]) => {
              const forms = tenses
                .map((tense) => byTense[tense]?.find((s) => s.person === person))
                .filter(Boolean)
              return (
                '<td>' +
                (forms.map(formLink).join('<span class="variant"> / </span>') || '—') +
                '</td>'
              )
            })
            .join('')
          return `<tr><th scope="row" lang="es-MX">${person}</th>${cells}</tr>`
        })
        .join('')
      return `<section class="block mood"><h2 id="${name}">${name}</h2>
      <div class="rows tableWrap"><table aria-labelledby="${name}">
      <thead><tr><th scope="col">Pronoun</th>${heading}</tr></thead>
      <tbody>${rows}</tbody></table></div></section>`
    })
    .join('')
}
function attribution(item) {
  if (!item.attribution) return ''
  const word = encodeURIComponent(item.text.toLowerCase().replaceAll(' ', '_'))
  return `Definition from
    <a href="https://en.wiktionary.org/wiki/${word}#Spanish" rel="noreferrer">English Wiktionary contributors</a>
    via <a href="https://kaikki.org/dictionary/rawdata.html" rel="noreferrer">Kaikki.org</a> ·
    <a href="https://creativecommons.org/licenses/by-sa/4.0/" rel="noreferrer">CC BY-SA 4.0</a>`
}
function translation(item) {
  const prompts = item.english || []
  if (!prompts.length)
    return item.meaning
      ? '<p>' + esc(item.meaning) + '</p>'
      : item.kind !== 'document'
        ? '<button class="fill" id="define">+ Add meaning</button>'
        : ''
  const meanings = prompts
    .map(
      (term) =>
        `<a class="reverse" lang="en-US" href="${href('en-' + term.id)}" title="See Mexican Spanish translations">${esc(term.text)}</a>`,
    )
    .join(' · ')
  const simple =
    prompts
      .map((term) => term.text.toLowerCase())
      .sort()
      .join('|') ===
    item.meaning
      .toLowerCase()
      .split(/[,;]/)
      .map((t) => t.trim())
      .sort()
      .join('|')
  return (
    (simple ||
    (prompts.some((t) => t.text === item.meaning) && prompts.length === 1) ||
    !item.meaning
      ? ''
      : '<p>' + esc(item.meaning) + '</p>') +
    '<p>' +
    meanings +
    '</p>'
  )
}
// Highlight the exact occurrence even when a word appears several times.
function sentenceText(it) {
  if (!it.issues?.length) return esc(it.text)
  let end = 0
  let html = ''
  for (const issue of it.issues) {
    html += esc(it.text.slice(end, issue.before.length))
    html += '<mark title="' + esc(issue.reason) + '">' + esc(issue.text) + '</mark>'
    end = issue.before.length + issue.text.length
  }
  return html + esc(it.text.slice(end))
}

function sourceIssues(it) {
  if (it.kind !== 'sentence') return ''
  return it.issues
    .map(
      (issue) => `<div class="sourceIssue">
    <div><strong>${issue.automatic ? 'Possible source error' : 'Source error'}</strong> · Excluded from practice</div>
    <p lang="es-MX">${esc(issue.text)}${issue.correction ? ' → <strong>' + esc(issue.correction) + '</strong>' : ''}</p>
    <p>${esc(issue.reason)}</p>
    <button class="fill" data-edit-issue="${issue.id}">Edit</button>
    <button class="fill" data-clear-issue="${issue.id}">Remove flag</button>
  </div>`,
    )
    .join('')
}

function updateIssues(id, issues) {
  if (page?.id === id) {
    page.issues = issues
    render()
  }
  repaso?.applyIssues(id, issues)
  if (study.query().flagged) library(true).catch((e) => toast(e.message))
}

function flagSource(id, source, initial, editId) {
  $('#fields').innerHTML = `
    <div class="bar"><h2>${editId ? 'Edit source error' : 'Flag source error'}</h2>
    <button class="iconBtn" type="button" aria-label="Close">${icon('x')}</button></div>
    <label>Select the affected wording<textarea id="issueSource" readonly lang="es-MX" rows="5"></textarea></label>
    <button type="button" class="fill" id="wholeSource">Select whole sentence</button>
    <div id="selection" lang="es-MX"></div>
    <label>Suggested wording <small>Optional</small><input id="correction" lang="es-MX" placeholder="Replacement for the selected text"></label>
    <label>What’s wrong?<textarea id="reason" required rows="2" placeholder="Explain the typo or missing words"></textarea></label>
    <p>Base keeps the original text. Repaso skips words and expressions that overlap the marked passage for everyone. Existing scores stay the same.</p>`
  const area = $('#issueSource')
  area.value = source
  $('#reason').value = initial?.reason || ''
  $('#correction').value = initial?.correction || ''
  // Textarea selection offsets count CRLF as a single character.
  const normalized = (text) => text.replace(/\r\n?/g, '\n')
  const position = (offset) => {
    let pos = 0
    for (let i = 0; i < offset; i++) pos += source.startsWith('\r\n', pos) ? 2 : 1
    return pos
  }
  let before, text
  function select() {
    const raw = source.slice(position(area.selectionStart), position(area.selectionEnd))
    text = raw.trim()
    before = source.slice(0, position(area.selectionStart) + raw.length - raw.trimStart().length)
    $('#selection').textContent = text ? '“' + text + '”' : 'Select text above to flag it.'
    $('#submit').disabled = !text
  }
  area.onselect = select
  area.onkeyup = area.onpointerup = select
  $('#wholeSource').onclick = () => {
    area.focus()
    area.select()
    select()
  }
  $('#cancel').onclick = $('#fields button').onclick = modal.oncancel = () => modal.close()
  $('#error').textContent = ''
  $('#submit').textContent = editId ? 'Save changes' : 'Save flag'
  modal.showModal()
  if (initial) {
    const start = normalized(initial.before).length
    area.focus()
    area.setSelectionRange(start, start + normalized(initial.text).length)
  } else area.focus()
  select()
  $('#form').onsubmit = async (event) => {
    event.preventDefault()
    const issue = { before, text, correction: $('#correction').value, reason: $('#reason').value }
    $('#submit').disabled = true
    try {
      const issues = await api('entries/' + id + '/issues', { replace: editId, issue })
      if (area.isConnected) modal.close()
      updateIssues(id, issues)
      toast('Source error saved in Base')
    } catch (error) {
      if (!area.isConnected) return
      $('#error').textContent = error.message
      $('#submit').disabled = false
    }
  }
}

function render() {
  const it = page
  $('.attribution').innerHTML = attribution(it)
  if (it.kind === 'english') {
    $('#detail').innerHTML = `<div class="hero"><div>
      <div class="eyebrow">${icon('languages')}American English</div>
      <h1 lang="en-US">${esc(it.text)}</h1>
      </div></div>${section('Mexican Spanish', it.translations)}`
    highlight()
    return
  }
  const parts = it.children.filter((x) => x.role === 'part')
  const grammar = it.children.filter((x) => x.role === 'grammar')
  const base = it.children.filter((x) => x.role === 'base')
  const selected = it.selected
  const annotations = [selected?.meaning, selected?.note].filter(Boolean).map(esc).join(' · ')
  const appearances = Array.from(
    new Map(
      [...it.parents, ...(selected?.parents || [])].map((parent) => [parent.id, parent]),
    ).values(),
  )
  const art = /papas fritas/i.test(it.text) && ['expression', 'sentence'].includes(it.kind)
  $('#detail').innerHTML = `<div class="hero ${art ? 'art' : ''}"><div>
    <div class="eyebrow">${icon(kinds[it.kind][2])}${esc(title(it))}</div>
    <h1 lang="es-MX">${sentenceText(it)}</h1>
    ${codex && it.kind === 'sentence' && !it.meaning && !it.sense ? '<button class="fill" id="translate">Translate with Codex</button>' : ''}
    ${translation(it)}
    ${it.kind === 'sentence' ? '<button class="fill" id="flagSource">Flag source error</button>' : ''}
    </div>${participles(it)}${art ? '<img src="/fries.svg" alt="">' : ''}</div>
    ${it.kind === 'sentence' ? '<button class="fill" id="reviewSentence" hidden></button>' : ''}
    ${sourceIssues(it)}
    ${it.note ? '<p class="note">' + esc(it.note) + '</p>' : ''}
    ${annotations ? '<p class="note"><strong>' + esc(selected.text) + '</strong> · ' + annotations + '</p>' : ''}
    ${study.inflections(it, path, href, esc)}
    ${study.learning(it, esc, codex)}
    ${it.source ? '<details class="source"><summary>Original text ' + icon('chevron-down') + '</summary><p>' + esc(it.source) + '</p></details>' : ''}
    ${section(it.kind === 'document' ? 'Sentences' : 'Breakdown', parts, true)}
    ${section(
      'Other expressions',
      it.children.filter((x) => x.role === 'alternative'),
    )}
    ${section('Base form', base)}
    ${it.slots?.some((s) => s.review) ? '<p class="note">* esMorph could not confirm this form for the indicated tense and person. Check it before studying.</p>' : ''}
    ${slots(it)}
    ${section('Grammar', grammar)}
    ${section('Same construction', it.examples || [])}
    ${section('Appears in', appearances)}`
  if (it.kind === 'sentence') reviewCards.markSentence($('#reviewSentence'), it.id)
  highlight()
}
async function load() {
  const serial = ++detailRequest
  const ids = location.hash
    .slice(1)
    .split('/')
    .map(routeId)
    .filter((n) => typeof n === 'string' || (Number.isSafeInteger(n) && n > 0))
    .slice(-30)
  if (!ids.length) ids.push(1)
  try {
    const entries = await Promise.all(ids.map(get))
    const next = await entryPage(entries.at(-1))
    if (serial !== detailRequest) return
    const sameVerb = next.kind === 'verb' && next.id === page?.id
    const focusedForm = document.activeElement.closest('.inflection')
    const focusIndex = focusedForm
      ? [...document.querySelectorAll('.inflection')].indexOf(focusedForm)
      : -1
    const offsets = [...document.querySelectorAll('.tableWrap')].map((el) => el.scrollLeft)
    path = ids
    page = next
    const sep = icon('chevron-right')
    $('#crumbs').innerHTML =
      `<button data-library="all">${icon('library')}Library</button>${sep}
      <button data-library="${kindOf(entries[0])}">${kinds[kindOf(entries[0])][0]}</button>` +
      entries
        .slice(0, -1)
        .map(
          (item, i) =>
            sep + '<a href="#' + ids.slice(0, i + 1).join('/') + '">' + esc(item.text) + '</a>',
        )
        .join('') +
      `<button class="copy" data-copy title="Copy text" aria-label="Copy text">${icon('copy')}</button>`
    if ($('#repaso').hidden) document.title = page.text + ' · Base'
    render()
    if ($('#learning [data-wait]')) watchAssessment(page.id)
    if (sameVerb && focusIndex >= 0) {
      document.querySelectorAll('.inflection')[focusIndex]?.focus({ preventScroll: true })
      document.querySelectorAll('.tableWrap').forEach((el, i) => (el.scrollLeft = offsets[i] || 0))
    } else {
      $('main').scrollTop = 0
      const selected = $('.inflection[aria-current]')
      if (selected) selected.scrollIntoView({ block: 'nearest', inline: 'center' })
    }
  } catch (e) {
    $('.attribution').replaceChildren()
    $('#detail').innerHTML = '<p>' + esc(e.message) + '</p><a href="/">Return to library</a>'
  }
}
let repaso
let libraryHash
async function route() {
  const practice = location.hash === '#repaso'
  document.body.classList.toggle('practicing', practice)
  $('#repaso').hidden = !practice
  $('#baseMode').setAttribute('aria-current', practice ? 'false' : 'page')
  $('#repasoMode').setAttribute('aria-current', practice ? 'page' : 'false')
  if (practice) {
    mobile(false)
    queue.hidePopover()
    document.title = 'Repaso · Base'
    repaso = await import('./repaso.js' + new URL(import.meta.url).search)
    if (!$('#repaso').hidden)
      repaso.show(page?.kind === 'sentence' ? page.id : undefined, flagSource)
    return
  }
  repaso?.hide()
  const changed = libraryHash !== location.hash
  libraryHash = location.hash
  $('#baseMode').href = libraryHash || '#'
  if (changed || !page) return load()
  document.title = page.text + ' · Base'
}
window.onhashchange = route
document.addEventListener('click', async (e) => {
  const a = e.target.closest('a')
  if (a) mobile(false)
  const b = e.target.closest('button')
  if (!b) return
  try {
    if (b.dataset.library) {
      $('#search').value = ''
      const k = b.dataset.library
      if (k !== 'all') expanded.add(k)
      await library()
      mobile(true)
      if (k === 'all' || study.query().flagged) $('#search').focus()
      else $('#library .' + k + ' button').focus()
    }
    if (b.dataset.view) {
      tree = b.dataset.view === 'tree'
      render()
    }
    if (b.dataset.expand) await expand(b)
    if (b.hasAttribute('data-copy')) {
      await navigator.clipboard.writeText(page.text)
      toast('Text copied')
    }
    if (b.id === 'translate') form('import', page.text)
    if (b.id === 'flagSource') flagSource(page.id, page.text)
    if (b.dataset.editIssue) {
      const issue = page.issues.find((i) => i.id === +b.dataset.editIssue)
      flagSource(page.id, page.text, issue, issue.id)
    }
    if (b.dataset.clearIssue) {
      const id = page.id
      const issues = await api('entries/' + id + '/issues', { remove: +b.dataset.clearIssue })
      updateIssues(id, issues)
      toast('Source flag removed')
    }
    if (b.id === 'define') form('define')
    if (b.dataset.review)
      study.review(+b.dataset.review === page.id ? page : page.selected, esc, api, async () => {
        await Promise.all([load(), library(true)])
        if ($('#learning')) $('#learning').open = true
        toast('Changes saved')
      })
    if (b.dataset.assess) {
      const current = page.id
      b.disabled = true
      try {
        const result = await api('assess', { task: b.dataset.assess, ids: [current] })
        toast(result.queued ? 'Assessment queued' : 'Already queued or assessed')
        await refreshAssessment(current)
      } finally {
        b.disabled = false
      }
    }
  } catch (e) {
    toast(e.message)
  }
})
let assessmentTimer
async function refreshAssessment(id) {
  const fresh = await get(id)
  if (page?.id !== id || !$('#learning')) return
  const open = $('#learning').open
  page.learning = fresh.learning
  $('#learning').outerHTML = study.learning(page, esc, codex)
  $('#learning').open = open
  if ($('#learning [data-wait]')) watchAssessment(id)
  else await library(true)
}
function watchAssessment(id) {
  clearTimeout(assessmentTimer)
  assessmentTimer = setTimeout(() => refreshAssessment(id).catch((e) => toast(e.message)), 3000)
}
reviewCards.setup(api, () => {
  if (page?.kind === 'sentence' && $('#reviewSentence'))
    reviewCards.markSentence($('#reviewSentence'), page.id)
  refreshLibrary().catch((error) => toast(error.message))
})
const modal = $('#modal')
$('#add').onclick = () => form('add')
$('#import').onclick = () => form('import')
function form(mode, text = '') {
  const importing = mode === 'import',
    adding = mode === 'add'
  const method = codex ? 'luna' : 'local'
  const title = importing ? 'Import text' : adding ? 'Add entry' : 'Add meaning'
  $('#fields').innerHTML =
    `<div class="bar"><h2>${title}</h2><button class="iconBtn" type="button" aria-label="Close">${icon('x')}</button></div>` +
    (importing
      ? `<label>Title <small>Optional</small><input name="title" placeholder="Article title"></label>
      <label>Mexican Spanish text<textarea lang="es-MX" required rows="7" name="text" placeholder="Paste a sentence, paragraph, or article…" autofocus></textarea></label>
      <label class="file">${icon('file-up')}Open a text file<input type="file" accept=".txt,.md,text/plain"></label>
      <p>${
        codex
          ? 'Base checks your library first, then sends new text to Codex. If Luna fails, Base retries with stronger models using additional credits.'
          : 'Codex is unavailable. Base will use local analysis only. Some translations may be blank.'
      }</p>`
      : (adding
          ? `<label>Type<select name="kind">${['word', 'verb', 'expression', 'grammar', 'sentence'].map((k) => '<option value="' + k + '">' + kinds[k][1] + '</option>').join('')}</select></label>
      <label>Entry<input name="text" required autofocus lang="es-MX" placeholder="Mexican Spanish word or phrase"></label>`
          : '<p>' + esc(page.text) + '</p>') +
        `<label>English meaning<input required name="meaning" placeholder="Translation or definition"></label>
    <label>Notes <small>Optional</small><textarea name="note" rows="2" placeholder="Usage or grammar"></textarea></label>` +
        (adding && page.kind !== 'english'
          ? `<label class="ai"><input name="connect" type="checkbox">Link as a component of “${esc(page.text)}”</label>`
          : ''))
  const controller = new AbortController()
  const cancel = () => {
    controller.abort()
    modal.close()
  }
  $('#cancel').onclick = $('#fields button').onclick = modal.oncancel = cancel
  $('#error').textContent = ''
  const submit = $('#submit')
  function ready() {
    submit.disabled = false
    submit.textContent = title
  }
  ready()
  if (importing) {
    $('[name=text]').value = text
    $('[type=file]').onchange = async (e) => {
      const file = e.target.files[0]
      if (file) {
        $('[name=text]').value = await file.text()
        $('[name=title]').value ||= file.name.replace(/\.[^.]*$/, '')
      }
    }
  }
  modal.showModal()
  $('#form').onsubmit = async (e) => {
    e.preventDefault()
    const fields = Object.fromEntries(new FormData(e.target))
    const { connect, ...data } = fields
    const controls = [
      ...document.querySelectorAll('#fields input, #fields textarea, #fields select'),
    ]
    controls.forEach((control) => (control.disabled = true))
    submit.disabled = true
    submit.textContent = importing ? 'Queuing…' : 'Saving…'
    $('#error').textContent = ''
    try {
      if (importing) {
        const { job_id } = await api('import?provider=' + method, data, controller.signal)
        if (controller.signal.aborted) return
        modal.close()
        toast('Import queued')
        updateQueue(job_id)
        return
      }
      if (!adding) data.id = page.id
      const payload = connect
        ? { id: page.id, [data.kind === 'grammar' ? 'grammar' : 'parts']: [data] }
        : data
      const id = (await api('entries', payload)).ids[0]
      if (controller.signal.aborted) return
      modal.close()
      $('#search').value = ''
      tree = false
      expanded.add((await get(id)).kind)
      location.hash = String(id)
      await Promise.all([library(), load()])
      toast('Entry saved')
    } catch (err) {
      if (!controller.signal.aborted) $('#error').textContent = err.message
    } finally {
      if (!controller.signal.aborted && modal.open) {
        controls.forEach((control) => (control.disabled = false))
        ready()
      }
    }
  }
}
// Hash navigation and refocusing the tab otherwise keep the old module alive.
const revision = new URL(import.meta.url).searchParams.get('v')
async function checkVersion() {
  const config = await api('config')
  codex = config.codex
  if (config.practice && !page && !location.hash) history.replaceState(null, '', '#repaso')
  if (config.revision === revision || modal.open) return false
  location.reload()
  return true
}
study.filters(() => {
  const q = study.query()
  const active = Object.values(q).filter((v) => v && v !== '0').length
  $('#activeFilters').textContent = active ? '· ' + active + ' active' : ''
  library().catch((e) => toast(e.message))
})
$('#import').disabled = true
checkVersion()
  .catch((e) => toast(e.message))
  .finally(() => {
    $('#import').disabled = false
    route()
  })
library().catch((e) => toast(e.message))

// Another process can insert through MCP while this tab is in the background.
window.addEventListener('focus', async () => {
  if ($('dialog[open]') || !page) return
  try {
    if (await checkVersion()) return
    await refreshLibrary()
  } catch (e) {
    toast(e.message)
  }
})

async function refreshLibrary() {
  if (!page) return library(true)
  const current = page
  const updated = await entryPage(await get(current.selected?.id ?? current.id))
  if (page !== current) return
  if (updated.id === page.id && JSON.stringify(updated) !== JSON.stringify(page)) {
    page = updated
    render()
  }
  await library(true)
}

const queue = $('#queue')
const isActive = (job) => job.status === 'queued' || job.status === 'running'
function jobRow(job) {
  let state = 'Queued'
  let action = ''
  if (job.status === 'running') {
    state =
      job.total && job.total === job.processed
        ? 'Saving entries'
        : job.total > 5
          ? `Analyzing · ${job.processed} of ${job.total} sentences done`
          : 'Processing'
  } else if (job.status === 'completed') {
    state = job.created
      ? `${job.created} new ${job.created === 1 ? 'entry' : 'entries'}`
      : 'Existing entries updated'
    action = `<a href="#${job.entry_id}">Open ${icon('chevron-right')}</a>`
  } else if (job.status === 'failed') {
    state = 'Failed'
    action = `<button data-retry="${job.id}">Retry</button>`
  }
  return `<div class="job ${job.status}">
    <div><b lang="es-MX" title="${esc(job.label)}">${esc(job.label)}</b>
    <small>${state}</small></div>${action}
    ${job.error ? '<p>' + esc(job.error) + '</p>' : ''}</div>`
}

let jobs,
  queueTimer,
  queueRequest = 0
const submitted = new Set()
async function updateQueue(jobId) {
  if (jobId) submitted.add(jobId)
  const request = ++queueRequest
  clearTimeout(queueTimer)
  try {
    const current = await api('imports')
    if (request !== queueRequest) return
    const active = current.filter(isActive).length
    const failed = current.some((job) => job.status === 'failed')
    const finished = current.filter(
      (job) =>
        !isActive(job) &&
        (submitted.has(job.id) ||
          (jobs && !jobs.some((old) => old.id === job.id && old.status === job.status))),
    )
    if (JSON.stringify(current) !== JSON.stringify(jobs)) {
      $('#pending').textContent = active || (failed ? '!' : '')
      $('#pending').classList.toggle('error', failed)
      $('#imports').setAttribute(
        'aria-label',
        `Imports, ${active} active${failed ? ', failed imports' : ''}`,
      )
      $('#jobs').innerHTML =
        current.map(jobRow).join('') || '<p class="muted">Your imports will appear here.</p>'
      jobs = current
    }
    for (const job of finished) submitted.delete(job.id)
    if (finished.length && !modal.open) {
      toast(
        finished.some((job) => job.status === 'failed')
          ? 'Import failed. Open Imports to retry.'
          : finished.length === 1
            ? 'Import complete'
            : finished.length + ' imports complete',
      )
    }
    if (finished.some((job) => job.status === 'completed')) await refreshLibrary()
  } catch (e) {
    if (request === queueRequest && queue.matches(':popover-open')) toast(e.message)
  } finally {
    if (request === queueRequest)
      queueTimer = setTimeout(() => updateQueue(), jobs?.some(isActive) ? 1500 : 12000)
  }
}
queue.addEventListener('toggle', () => {
  if (queue.matches(':popover-open')) updateQueue()
})
queue.onclick = async (e) => {
  if (e.target.closest('a')) queue.hidePopover()
  const retry = e.target.closest('[data-retry]')
  if (!retry) return
  retry.disabled = true
  try {
    const { job_id } = await api('imports/' + retry.dataset.retry + '/retry', {})
    await updateQueue(job_id)
  } catch (error) {
    toast(error.message)
  } finally {
    retry.disabled = false
  }
}
window.addEventListener('focus', () => updateQueue())
updateQueue()
