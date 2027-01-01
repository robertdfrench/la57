const panel = document.getElementById('repaso')
const root = panel.shadowRoot
const $ = (id) => root.getElementById(id)
const statsButton = document.getElementById('repasoStats')
const settingsButton = document.getElementById('repasoSettings')
const speech = window.speechSynthesis
const preferences = JSON.parse(localStorage.getItem('repaso.settings') || '{}')
let { size = 10, queue = [] } = preferences
// Migrate active selections once. A saved queue always keeps its order.
if (!queue.length && !preferences.queued && preferences.focus?.length) queue = preferences.focus
let started = false
let nextDue = Infinity
let cards = [],
  index = 0,
  correct = 0,
  feedback = null,
  saving = false
let loading

const headerScore = document.getElementById('repasoScore')
let scoreVersion = 0

function showScore(score) {
  scoreVersion++
  const value = BigInt(score).toLocaleString('en-US')
  headerScore.textContent = value
  headerScore.title = value + (score === '1' ? ' point' : ' points')
  return headerScore.title
}

async function refreshScore() {
  const version = ++scoreVersion
  try {
    const stats = await request('stats')
    if (version === scoreVersion) showScore(stats.score)
  } catch {
    if (version === scoreVersion) headerScore.textContent = '—'
  }
}

document.addEventListener('visibilitychange', () => {
  if (!document.hidden && !panel.hidden) refreshScore()
})

export function show(first, flagSource) {
  refreshScore()
  $('flagSource').onclick = () => {
    const card = cards[index]
    if (!card || saving) return
    flagSource(card.context.sentence, card.front, card.context)
  }
  if (!started) {
    started = true
    start(first)
  } else focusAction()
}

// Remove newly flagged prompts from the pending round without submitting
// an answer. Keep already graded cards in the round totals.
export function applyIssues(sentence, issues) {
  const current = cards[index]
  const count = cards.length
  cards = cards.filter((card, i) => {
    if (i < index || (i === index && feedback)) return true
    const target = card.context
    if (target.sentence !== sentence) return true
    return !issues.some(
      (issue) =>
        issue.before.length < target.before.length + target.text.length &&
        target.before.length < issue.before.length + issue.text.length,
    )
  })
  if (count === cards.length) return
  if (cards[index] !== current) $('attempt').value = ''
  render()
}

export function hide() {
  soundOff()
  for (const dialog of root.querySelectorAll('dialog[open]')) dialog.close()
}

async function request(path, options) {
  const response = await fetch('/api/repaso/' + path, options)
  if (!response.ok) {
    const error = new Error(await response.text())
    error.status = response.status
    throw error
  }
  return response.json()
}

function soundOff() {
  if ($('listen').classList.contains('playing')) speech?.cancel()
  $('audioError').textContent = ''
  $('listen').classList.remove('playing')
}

function focusAction() {
  if (!panel.hidden && !reader.open && !root.querySelector('dialog:modal')) {
    const action = $('attempt').hidden ? $('submit') : $('attempt')
    action.focus({ preventScroll: true })
  }
}

// Align words so an omission doesn't highlight everything that follows it.
// Highlighting is explanatory only. The server checks the complete answer.
function compare(expected, typed) {
  // Keep dialogue punctuation visible, outside the words being compared.
  function split(text) {
    const clean = text.replace(/[\u200b\ufeff]/gu, '').trim()
    const start = clean.match(/^[\s¿¡—–"'“”‘’«»]*(?:-(?!\p{N})[\s¿¡—–"'“”‘’«»]*)?/u)[0]
    const rest = clean.slice(start.length)
    const end = rest.match(/[\s.!?…—–"'“”‘’«»]*$/u)[0]
    const words = rest
      .slice(0, rest.length - end.length)
      .split(/\s+/)
      .filter(Boolean)
    return { start, words, end }
  }
  const a = split(expected),
    b = split(typed)
  if (a.words.length * b.words.length > 250000) return
  const normalize = (word) =>
    word
      .normalize()
      .toLowerCase()
      .replace(/[’‘]/g, "'")
      .replace(/[“”«»]/g, '"')
  const x = a.words.map(normalize),
    y = b.words.map(normalize)
  const matches = Array.from({ length: x.length + 1 }, () => new Uint16Array(y.length + 1))
  for (let i = x.length - 1; i >= 0; i--)
    for (let j = y.length - 1; j >= 0; j--)
      matches[i][j] =
        x[i] === y[j] ? 1 + matches[i + 1][j + 1] : Math.max(matches[i + 1][j], matches[i][j + 1])
  const sharedA = new Set(),
    sharedB = new Set()
  let i = 0,
    j = 0
  while (i < x.length && j < y.length) {
    if (x[i] === y[j]) {
      sharedA.add(i++)
      sharedB.add(j++)
    } else if (matches[i + 1][j] >= matches[i][j + 1]) i++
    else j++
  }
  function highlight(el, { start, words, end }, shared) {
    el.replaceChildren(start)
    words.forEach((word, n) => {
      if (n) el.append(' ')
      if (shared.has(n)) el.append(word)
      else {
        const mark = document.createElement('mark')
        mark.textContent = word
        el.append(mark)
      }
    })
    el.append(end)
  }
  highlight($('answer'), a, sharedA)
  highlight($('detail'), b, sharedB)
}

const reader = $('reader')
const wide = matchMedia('(min-width: 900px)')
let sourceRequest, displayedId, copyTimer

function cardTools(card) {
  $('dispute').hidden = !card || Boolean(card.disputed)
  if (displayedId !== card?.id) {
    $('disputeDialog').close()
    $('disputeStatus').textContent = ''
  }
  $('readSource').hidden = !card
  if (displayedId === card?.id) return
  displayedId = card?.id
  reader.close()
  $('cardId').hidden = !card
  $('copied').textContent = ''
  if (!card) return
  const { key, context } = card
  const reference = [context.sentence, key.entry, key.prompt]
  $('cardId').firstElementChild.textContent = 'Card #' + reference.join('-')
}

$('cardId').onclick = async () => {
  const id = displayedId
  const label = $('cardId').firstElementChild
  try {
    await navigator.clipboard.writeText(label.textContent)
    if (id !== displayedId) return
    $('copied').textContent = 'Card ID copied'
  } catch {
    if (id !== displayedId) return
    window.getSelection().selectAllChildren(label)
    $('copied').textContent = 'Select the card ID to copy it'
  }
  clearTimeout(copyTimer)
  copyTimer = setTimeout(() => ($('copied').textContent = ''), 2000)
  focusAction()
}

// Scroll only the text pane. Keep the controls and the page stationary.
function centerText(pane, target) {
  if (!target || pane.scrollHeight <= pane.clientHeight) return
  const box = target.getBoundingClientRect()
  const space = Math.max(0, (pane.clientHeight - box.height) / 2)
  pane.scrollTop += box.top - pane.getBoundingClientRect().top - space
}

function locateSentence() {
  centerText($('passage'), $('passage').querySelector('mark'))
}

async function loadSource() {
  sourceRequest?.abort()
  sourceRequest = new AbortController()
  const { signal } = sourceRequest
  const { sentence, documents } = cards[index].context
  const doc = documents[$('sourceChoice').selectedIndex]
  $('sourceTitle').textContent = doc.title
  $('sourceMessage').textContent = 'Loading…'
  $('locate').hidden = true
  $('passage').replaceChildren()
  try {
    const query = new URLSearchParams({ sentence, document: doc.id })
    const { before, text, after } = await request('source?' + query, { signal })
    if (signal.aborted || !reader.open) return
    const mark = document.createElement('mark')
    mark.textContent = text
    $('passage').replaceChildren(before, mark, after)
    $('sourceMessage').textContent = text
      ? ''
      : 'The sentence couldn’t be located in this document.'
    $('locate').hidden = !text
    locateSentence()
  } catch {
    if (!signal.aborted)
      $('sourceMessage').textContent = 'Couldn’t load the document. Reopen it to try again.'
  }
}

function showReader() {
  if (wide.matches) reader.show()
  else reader.showModal()
  $('readSource').setAttribute('aria-expanded', 'true')
}

$('readSource').onclick = () => {
  if (reader.open) return reader.close()
  const card = cards[index]
  const docs = card.context.documents
  $('sourceChoice').replaceChildren(...docs.map((d) => new Option('#' + d.id + ' · ' + d.title)))
  $('sourceChoice').hidden = docs.length < 2
  showReader()
  if (docs.length) return loadSource()
  $('sourceTitle').textContent = 'Standalone sentence'
  $('sourceMessage').textContent = ''
  $('locate').hidden = true
  $('passage').textContent = card.front
}
$('sourceChoice').onchange = loadSource
$('locate').onclick = locateSentence
wide.onchange = () => {
  if (!reader.open) return
  reader.close()
  showReader()
  locateSentence()
}
panel.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && reader.open && !root.querySelector(':modal')) reader.close()
})
reader.addEventListener('close', () => {
  if (reader.open) return
  sourceRequest?.abort()
  $('readSource').setAttribute('aria-expanded', 'false')
  $('passage').replaceChildren()
})

function display({ label, prompt, answer = '', extra, action, spoken }) {
  soundOff()
  const card = cards[index]
  const newCard = displayedId !== card?.id
  cardTools(card)
  $('desk').classList.toggle('studying', Boolean(card))
  const target = card?.context
  $('card').classList.toggle('context', Boolean(target))
  $('direction').hidden = !card
  $('status').textContent = card ? (card.reviews ? 'Review' : 'New') : ''
  $('label').textContent = label || ''
  if (target) {
    const word = document.createElement('a')
    word.href = '#' + card.key.entry
    word.title = 'Open entry in Base'
    word.textContent = target.text
    $('prompt').replaceChildren(target.before, word, target.after)
  } else {
    $('prompt').textContent = prompt
  }
  $('prompt').lang = card ? 'es-MX' : 'en-US'
  $('prompt').classList.toggle('long', prompt.length > 12)
  $('prompt').classList.toggle('very-long', prompt.length > 85)
  $('prompt').classList.toggle('extended', prompt.length > 220)
  $('answer').classList.toggle('long', answer.length > 14)
  $('answer').classList.toggle('very-long', answer.length > 85)
  $('answer').textContent = answer
  $('roundNote').textContent = card ? '' : extra || ''
  $('extra').textContent = card ? extra || '' : ''
  $('translation').hidden = !answer
  $('translation').scrollTop = 0
  $('error').textContent = ''
  $('listen').hidden = !spoken || !speech
  $('listen').dataset.text = spoken || ''
  const typing = Boolean(card && action) && !feedback
  if (newCard) {
    $('question').scrollTop = 0
    centerText($('question'), $('prompt').querySelector('a'))
  }
  $('feedback').scrollTop = 0
  $('attempt').hidden = $('attempt').disabled = !typing
  $('feedback').hidden = !feedback
  $('submit').disabled = !action
  $('submit').firstElementChild.textContent = action || 'Loading…'
  const position = Math.min(index + 1, cards.length)
  $('counter').textContent = cards.length ? position + ' / ' + cards.length : ''
  $('meter').replaceChildren(
    ...cards.map((_, i) => {
      const step = document.createElement('i')
      if (i < position) step.className = 'filled'
      return step
    }),
  )
  panel.scrollTop = 0
  if (action) focusAction()
}

function render() {
  const card = cards[index]
  if (!card) {
    display(
      cards.length
        ? {
            label: 'Round complete',
            prompt: correct + ' / ' + cards.length,
            extra:
              correct === cards.length
                ? 'You got every card right!'
                : cards.some((item) => item.disputed)
                  ? 'Disputed cards return to their schedule after LLM review.'
                  : 'Missed cards come back after a minute.',
            action: 'Next round',
          }
        : {
            prompt: 'All caught up',
            extra: Number.isFinite(nextDue)
              ? 'Next review · ' + new Date(nextDue).toLocaleString()
              : queue.length
                ? 'No new cards in unlocked documents. Check your queue in Settings.'
                : 'No cards available. Check Stats for pending disputes or import more sentences in Base.',
            action: 'Check again',
          },
    )
    return
  }
  const reveal = feedback?.correct ? null : feedback
  display({
    label: 'What does the underlined ' + (card.context.expression ? 'expression' : 'word') + ' mean here?',
    answer: reveal?.answer,
    extra: reveal?.translation,
    prompt: card.front,
    action: feedback ? (index + 1 === cards.length ? 'See results' : 'Next card') : 'Check answer',
    spoken: card.front,
  })
  if (feedback) {
    const { correct, next_days, answer } = feedback
    const typed = $('attempt').value.trim()
    $('feedback').classList.toggle('missed', !correct)
    $('feedback')
      .querySelector('use')
      .setAttribute('href', correct ? '#check' : '#cross')
    $('verdict').textContent = correct
      ? 'Correct'
      : card.disputed
        ? 'Missed'
        : 'Missed · Review in 1 min'
    $('detail').textContent = correct
      ? card.disputed
        ? 'Grade saved'
        : 'Next review in ' + next_days + (next_days === 1 ? ' day' : ' days')
      : typed
    if (!correct) {
      compare(answer, typed)
      $('detail').prepend('You typed “')
      $('detail').append('”')
    }
  }
}

function start(first) {
  localStorage.setItem('repaso.settings', JSON.stringify({ size, queue }))
  cards = []
  index = correct = 0
  feedback = null
  $('attempt').value = ''
  return loadRemaining(first)
}

async function loadRemaining(first) {
  loading?.abort()
  loading = new AbortController()
  const { signal } = loading
  const remaining = (cards.length || size) - index
  if (!index) display({ prompt: 'Loading…' })
  $('submit').disabled = true
  try {
    const query = new URLSearchParams({ size: remaining })
    if (first) query.set('first', first)
    if (queue.length) query.set('queue', queue.join(','))
    const result = await request('session?' + query, { signal })
    if (signal.aborted) return
    nextDue = result.next_due ? result.next_due * 1000 : Infinity
    cards.splice(index, remaining, ...result.cards)
    render()
  } catch (error) {
    if (signal.aborted) return
    if (cards[index]) render()
    else display({ prompt: 'Cards unavailable', extra: error.message, action: 'Try again' })
  }
}

$('practice').onsubmit = async (event) => {
  event.preventDefault()
  if (saving) return
  if (!cards[index]) return start()
  if (feedback) {
    reader.close()
    index++
    feedback = null
    $('attempt').value = ''
    // Older reviews already in the queue still take precedence.
    if (cards[index]?.reviews === 0 && Date.now() >= nextDue) return loadRemaining()
    render()
    return
  }
  const answer = $('attempt').value.trim()
  if (!answer) {
    $('error').textContent = 'Type an answer first.'
    focusAction()
    return
  }

  settingsButton.disabled = true
  saving = true
  const controls = ['submit', 'attempt', 'readSource', 'dispute']
  controls.forEach((id) => ($(id).disabled = true))
  $('error').textContent = ''
  try {
    feedback = await request('review', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: cards[index].id, answer }),
    })
    showScore(feedback.score)
    if (feedback.correct) correct++
    const interval = feedback.correct ? feedback.next_days * 86400000 : 60000
    nextDue = Math.min(nextDue, Date.now() + interval)
  } catch (error) {
    if (error.status === 409) {
      cards = []
      display({ prompt: 'Reload cards', extra: error.message, action: 'New round' })
    } else {
      $('error').textContent = 'Couldn’t check your answer. ' + error.message + ' Try again.'
    }
  } finally {
    controls.forEach((id) => ($(id).disabled = false))
    settingsButton.disabled = false
    saving = false
    if (feedback) render()
    else {
      $('attempt').disabled = $('attempt').hidden
      focusAction()
    }
  }
}

$('listen').onclick = () => {
  soundOff()
  const utterance = new SpeechSynthesisUtterance($('listen').dataset.text)
  utterance.lang = 'es-MX'
  utterance.rate = 0.9
  utterance.onend = () => $('listen').classList.remove('playing')
  utterance.onerror = (event) => {
    $('listen').classList.remove('playing')
    if (!['interrupted', 'canceled'].includes(event.error))
      $('audioError').textContent = 'Spanish audio is unavailable on this device.'
  }
  focusAction()
  $('listen').classList.add('playing')
  speech.speak(utterance)
}

const disputeDialog = $('disputeDialog')
$('dispute').onclick = () => {
  if (saving || !cards[index]) return
  $('disputeError').textContent = ''
  disputeDialog.showModal()
}

async function dispute(reason) {
  const card = cards[index]
  if (saving || !card || card.disputed) return
  saving = true
  const buttons = [...disputeDialog.querySelectorAll('button'), settingsButton, $('dispute')]
  buttons.forEach((button) => (button.disabled = true))
  $('disputeError').textContent = ''
  try {
    const result = await request('dispute', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: card.id, reason }),
    })
    if (card !== cards[index]) return
    disputeDialog.close()
    card.disputed = reason
    if (!feedback) {
      cards.splice(index, 1)
      $('attempt').value = ''
    }
    render()
    $('disputeStatus').textContent = result.available
      ? 'Disputed card paused for review.'
      : 'Disputed card paused. Review will start when Codex is available.'
    const link = document.createElement('a')
    link.href = '#' + card.key.entry
    link.textContent = 'View Base entry'
    $('disputeStatus').append(' ', link)
  } catch (error) {
    $('disputeError').textContent = error.message
  } finally {
    saving = false
    buttons.forEach((button) => (button.disabled = false))
    focusAction()
  }
}
$('answerIncorrect').onclick = () => dispute('answer_incorrect')
$('illPosed').onclick = () => dispute('ill_posed')

const documentList = $('documentList')
const findDocument = $('findDocument')
const queueList = $('documentQueue')
let draftQueue, documentRequest
const documents = new Map()

function documentText(doc, status = '') {
  const info = document.createElement('span')
  info.className = 'documentText'
  const title = document.createElement('span')
  title.textContent = doc.title
  title.title = doc.title
  const detail = document.createElement('small')
  const progress = doc.total ? doc.completed + '/' + doc.total + ' correct · ' + doc.percent + '%' : 'No cards'
  detail.textContent = (status || '#' + doc.id) + ' · ' + progress
  info.append(title, detail)
  return info
}

function documentButton(text, label, action, disabled = false) {
  const button = document.createElement('button')
  button.type = 'button'
  button.textContent = text
  button.title = label
  button.setAttribute('aria-label', label)
  button.disabled = disabled
  button.onclick = action
  return button
}

function updateQueue() {
  const count = draftQueue.length
  $('queueCount').textContent = count ? '(' + count + ')' : ''
  $('clearQueue').hidden = !count
  $('queueHelp').hidden = !count
  $('emptyQueue').hidden = count > 0 || !documents.size
  queueList.hidden = !count
  const items = []
  let locked = false
  draftQueue.forEach((id, i) => {
    const doc = documents.get(id)
    if (!doc) return
    const status = !doc.total ? 'Skipped' : locked ? 'Locked' : doc.percent >= 95 ? 'Unlocked' : 'Current'
    if (status === 'Current') locked = true
    const item = document.createElement('li')
    item.classList.toggle('current', status === 'Current')
    const number = document.createElement('span')
    number.textContent = i + 1
    const move = (offset) => {
      draftQueue.splice(i, 1)
      draftQueue.splice(i + offset, 0, id)
      updateQueue()
      const row = queueList.children[i + offset]
      row.querySelector('button:enabled').focus({ preventScroll: true })
      row.scrollIntoView({ block: 'nearest' })
    }
    const remove = () => {
      draftQueue.splice(i, 1)
      updateQueue()
      const next = queueList.children[Math.min(i, draftQueue.length - 1)]
      if (next) next.lastElementChild.focus()
      else findDocument.focus()
    }
    item.append(
      number,
      documentText(doc, status),
      documentButton('↑', 'Move up · ' + doc.title, () => move(-1), i === 0),
      documentButton('↓', 'Move down · ' + doc.title, () => move(1), i === count - 1),
      documentButton('×', 'Remove · ' + doc.title, remove),
    )
    items.push(item)
  })
  queueList.replaceChildren(...items)
  for (const button of documentList.querySelectorAll('button')) {
    const id = Number(button.value)
    const added = draftQueue.includes(id)
    button.textContent = added ? 'Added' : '+ Add'
    button.disabled = added || !documents.get(id).total
  }
}

function filterDocuments() {
  const fold = (text) => text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '')
  const query = fold(findDocument.value.trim())
  let visible = 0
  for (const row of documentList.children) {
    row.hidden = !fold(row.dataset.search).includes(query)
    if (!row.hidden) visible++
  }
  $('documentMessage').textContent = visible ? '' : 'No matching documents.'
}
findDocument.oninput = filterDocuments
findDocument.onkeydown = (event) => {
  if (event.key === 'Enter') event.preventDefault()
}
$('clearQueue').onclick = () => {
  draftQueue = []
  updateQueue()
}

async function loadDocuments() {
  documentRequest?.abort()
  documentRequest = new AbortController()
  const { signal } = documentRequest
  draftQueue = [...queue]
  documents.clear()
  documentList.replaceChildren()
  queueList.replaceChildren()
  findDocument.value = ''
  findDocument.hidden = true
  $('queueCount').textContent = ''
  $('clearQueue').hidden = $('queueHelp').hidden = $('emptyQueue').hidden = true
  queueList.hidden = true
  $('documentMessage').textContent = 'Loading documents…'
  try {
    const docs = await request('documents', { signal })
    if (signal.aborted) return
    for (const doc of docs) {
      documents.set(doc.id, doc)
      const row = document.createElement('div')
      row.dataset.search = '#' + doc.id + ' ' + doc.title
      const add = documentButton('+ Add', 'Add to queue · ' + doc.title, () => {
        draftQueue.push(doc.id)
        updateQueue()
        queueList.scrollTop = queueList.scrollHeight
      })
      add.value = doc.id
      row.append(documentText(doc), add)
      documentList.append(row)
    }
    draftQueue = draftQueue.filter((id) => documents.has(id))
    updateQueue()
    findDocument.hidden = !docs.length
    $('documentMessage').textContent = docs.length ? '' : 'Import a document in Base to start.'
  } catch (error) {
    if (!signal.aborted) $('documentMessage').textContent = 'Couldn’t load documents. Reopen settings to retry.'
  }
}

settingsButton.onclick = () => {
  $('size').value = size
  loadDocuments()
  $('settingsDialog').showModal()
  $('settingsBody').scrollTop = 0
}
$('settingsDialog').querySelector('form').onsubmit = (event) => {
  event.preventDefault()
  $('settingsDialog').close()
  const changed = queue.length !== draftQueue.length || queue.some((id, i) => draftQueue[i] !== id)
  if (changed || size !== Number($('size').value)) {
    queue = draftQueue
    size = Number($('size').value)
    start()
  }
}

const retryReviews = $('retryReviews')
retryReviews.onclick = async () => {
  retryReviews.disabled = true
  try {
    const result = await request('dispute/retry', { method: 'POST' })
    retryReviews.hidden = true
    $('reviewNote').textContent = result.queued
      ? 'Reviews queued. Cards stay paused during review.'
      : 'No failed reviews to retry.'
  } catch (error) {
    $('reviewNote').textContent = error.message
  } finally {
    retryReviews.disabled = false
  }
}

statsButton.onclick = async () => {
  $('reviewNote').textContent = ''
  retryReviews.hidden = true
  const dialog = $('statsDialog')
  const table = dialog.querySelector('tbody')
  table.replaceChildren()
  $('summary').textContent = 'Loading…'
  dialog.showModal()
  try {
    const stats = await request('stats')
    if (stats.awaiting_review) {
      const count = stats.awaiting_review
      const failed = stats.failed_reviews
      $('reviewNote').textContent =
        count + (count === 1 ? ' card' : ' cards') + ' paused for review.'
      if (failed) {
        $('reviewNote').textContent += ' ' + failed + (failed === 1 ? ' review' : ' reviews') + ' failed.'
        retryReviews.hidden = false
      }
    }
    $('summary').textContent = showScore(stats.score)
    const { active_days: active, window_days: days } = stats
    const activity = days
      ? active + '/' + days + (days === 1 ? ' day' : ' days') + ' (' + Math.round((100 * active) / days) + '%)'
      : 'No activity yet'
    for (const [name, value] of [
      ['Available vocabulary', stats.available.toLocaleString('en-US')],
      ['Mastered vocabulary', stats.mastered.toLocaleString('en-US')],
      ['Activity rate', activity],
    ]) {
      const row = table.insertRow()
      row.insertCell().textContent = name
      row.insertCell().textContent = value
    }
  } catch (error) {
    $('summary').textContent = error.message
  }
}

for (const dialog of root.querySelectorAll('dialog')) {
  dialog.querySelector('[aria-label="Close"]').onclick = () => dialog.close()
  dialog.onclick = (event) => {
    if (event.target !== dialog) return
    const box = dialog.getBoundingClientRect()
    if (
      event.clientX < box.left ||
      event.clientX > box.right ||
      event.clientY < box.top ||
      event.clientY > box.bottom
    )
      dialog.close()
  }
  dialog.onclose = focusAction
}

$('practice').onkeydown = (event) => {
  if (event.key !== 'Enter' || event.isComposing) return
  if (event.repeat) return event.preventDefault()
  if (event.target === $('attempt') && !event.shiftKey) {
    event.preventDefault()
    $('practice').requestSubmit()
  }
}
