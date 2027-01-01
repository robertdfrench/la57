// Base reviews are shared editorial decisions. Student answers never enter this view.
const $ = (id) => document.getElementById(id)
const dialog = $('cardReview')
const form = $('humanDecision')
const endpoint = 'repaso/ambiguous'
let api, onChange, sentence, serial = 0
let items, total, index, offset, query, before, target
let saving = false

export function setup(request, refresh) {
  api = request
  onChange = refresh
  $('ambiguousCards').onclick = () => openReview()
}

export async function markSentence(button, id) {
  try {
    const data = await api(endpoint + '?sentence=' + id)
    if (!button.isConnected) return
    button.hidden = !data.total
    button.textContent = 'Ambiguous cards (' + data.total + ')'
    button.onclick = () => openReview(id)
  } catch {
    // The library and the main queue remain usable if this lookup fails.
    button.hidden = true
  }
}

function openReview(id) {
  sentence = id
  query = $('reviewQuery').value = ''
  $('reviewSearch').hidden = Boolean(id)
  dialog.showModal()
  load(0)
}

$('closeReview').onclick = () => dialog.close()
dialog.onclose = () => { serial++ }
$('reviewSentenceLink').onclick = () => dialog.close()
$('reviewSearch').onsubmit = (event) => {
  event.preventDefault()
  if (saving) return
  query = $('reviewQuery').value.trim()
  load(0)
}

async function load(start, last = false) {
  const request = ++serial
  form.hidden = true
  $('reviewError').textContent = ''
  $('reviewPosition').textContent = 'Checking meanings…'
  $('reviewBack').disabled = $('reviewNext').disabled = true
  const params = new URLSearchParams({ offset: start, q: query })
  if (sentence) params.set('sentence', sentence)
  try {
    const data = await api(endpoint + '?' + params)
    if (request !== serial) return
    if (!data.items.length && start) return load(0)
    offset = start
    total = data.total
    items = data.items
    render(last ? items.length - 1 : 0)
  } catch (error) {
    if (request !== serial) return
    $('reviewPosition').textContent = 'Couldn’t load ambiguous cards'
    $('reviewError').textContent = error.message
  }
}

$('reviewBack').onclick = () => index ? render(index - 1) : load(Math.max(0, offset - 30), true)
$('reviewNext').onclick = () => index + 1 < items.length ? render(index + 1) : load(offset + items.length)

function highlight() {
  const mark = document.createElement('mark')
  mark.textContent = target
  const front = items[index].front
  $('reviewFront').replaceChildren(before, mark, front.slice(before.length + target.length))
  $('approveExample').disabled = !target || saving
}

function render(next) {
  index = next
  const item = items[index]
  form.hidden = !item
  $('reviewBack').disabled = saving || offset + index === 0
  $('reviewNext').disabled = saving || offset + index + 1 >= total
  $('reviewError').textContent = ''
  $('reviewPosition').textContent = item
    ? (offset + index + 1) + ' of ' + total + ' awaiting review'
    : query ? 'No matching cards.' : 'No ambiguous cards left to review.'
  if (!item) return
  $('reviewTerm').textContent = item.term
  $('reviewSentenceLink').href = '#' + item.sentence
  $('reviewSentenceLink').textContent = 'Sentence #' + item.sentence
  $('reviewReason').textContent = item.escalation ? item.escalation.reason + ' · ' + item.reason : item.reason
  $('reviewTranslation').textContent = item.translation
  $('disputedAnswer').textContent = item.escalation ? 'Disputed answer · ' + item.escalation.answer : ''
  before = item.before
  target = item.target
  $('reviewSource').value = item.front
  $('reviewSpan').open = !target
  highlight()
  const answer = $('contextAnswer')
  answer.value = ''
  const options = new Set(item.choices)
  if (item.escalation) options.add(item.escalation.answer)
  $('reviewChoices').replaceChildren(...Array.from(options, (meaning) => {
    const button = document.createElement('button')
    button.type = 'button'
    button.textContent = meaning
    button.onclick = () => {
      answer.value = meaning
      answer.focus()
    }
    return button
  }))
  dialog.scrollTop = 0
}

$('useSelection').onclick = () => {
  const source = $('reviewSource')
  const selection = source.value.slice(source.selectionStart, source.selectionEnd)
  if (!selection.trim()) {
    $('reviewError').textContent = 'Select the passage first.'
    return
  }
  before = source.value.slice(0, source.selectionStart + selection.search(/\S/))
  target = selection.trim()
  $('reviewSpan').open = false
  $('reviewError').textContent = ''
  highlight()
}

function busy(value) {
  saving = value
  for (const el of dialog.querySelectorAll('input,button')) el.disabled = value
  $('reviewBack').disabled = value || offset + index === 0
  $('reviewNext').disabled = value || offset + index + 1 >= total
  $('approveExample').disabled = value || !target
}
dialog.oncancel = (event) => { if (saving) event.preventDefault() }

async function decide(action) {
  if (saving || !items[index]) return
  const body = { item: items[index], action }
  if (action === 'approve') Object.assign(body, { before, target, answer: $('contextAnswer').value.trim() })
  busy(true)
  $('reviewError').textContent = ''
  try {
    await api(endpoint, body)
  } catch (error) {
    $('reviewError').textContent = error.message
    return
  } finally {
    busy(false)
  }
  total--
  items.splice(index, 1)
  onChange()
  if (!dialog.open) return
  if (!items.length && total) return load(offset)
  render(Math.min(index, Math.max(0, items.length - 1)))
}

form.onsubmit = (event) => {
  event.preventDefault()
  decide('approve')
}
$('excludeExample').onclick = () => decide('exclude')
