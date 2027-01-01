const panel = document.getElementById('repaso')
const root = panel.shadowRoot
const $ = (id) => root.getElementById(id)
const statsButton = document.getElementById('repasoStats')
const settingsButton = document.getElementById('repasoSettings')
const speech = window.speechSynthesis
const preferences = JSON.parse(localStorage.getItem('repaso.settings') || '{}')
let { size = 10, exercise: from = 'context', focus = [] } = preferences
let started = false
let nextDue = Infinity
let cards = [],
  index = 0,
  correct = 0,
  feedback = null,
  saving = false
let loading

export function show(first, flagSource) {
  $('flagSource').onclick = () => {
    const card = cards[index]
    if (!card || saving) return
    const id = card.context?.sentence ?? card.key.entry
    const source = sourceSentence(card)
    flagSource(id, source, card.context ?? { before: '', text: source })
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
    if ((target?.sentence ?? card.key.entry) !== sentence) return true
    if (!target) return issues.length === 0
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

// A Spanish source would give away an unanswered English-to-Spanish card.
function sourceSentence(card) {
  return card.key.from === 'english'
    ? feedback?.original_answer ?? feedback?.answer
    : card.original_front ?? card.front
}

function cardTools(card) {
  $('dispute').hidden = !card || Boolean(card.disputed)
  if (displayedId !== card?.id) {
    $('disputeDialog').close()
    $('disputeStatus').textContent = ''
  }
  $('readSource').hidden = !card || !sourceSentence(card)
  if (displayedId === card?.id) return
  displayedId = card?.id
  reader.close()
  $('cardId').hidden = !card
  $('copied').textContent = ''
  if (!card) return
  const { key, context } = card
  const reference = context
    ? [context.sentence, key.entry, key.prompt]
    : [key.entry, key.from === 'spanish' ? 'ES' : 'EN']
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
  const docs = card.context?.documents ?? []
  $('sourceChoice').replaceChildren(...docs.map((d) => new Option('#' + d.id + ' · ' + d.title)))
  $('sourceChoice').hidden = docs.length < 2
  showReader()
  if (docs.length) return loadSource()
  $('sourceTitle').textContent = card.context ? 'Standalone sentence' : 'Source sentence'
  $('sourceMessage').textContent = ''
  $('locate').hidden = true
  $('passage').textContent = sourceSentence(card)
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
  const spanish = card?.key.from === 'spanish' || Boolean(target)
  $('card').classList.toggle('context', Boolean(target))
  $('direction').hidden = !card
  $('source').textContent = spanish ? '🇲🇽  Spanish' : '🇺🇸  English'
  $('target').textContent = spanish ? '🇺🇸  English' : '🇲🇽  Spanish'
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
  $('prompt').lang = spanish ? 'es-MX' : 'en-US'
  $('prompt').classList.toggle('long', prompt.length > 12)
  $('prompt').classList.toggle('very-long', prompt.length > 85)
  $('prompt').classList.toggle('extended', prompt.length > 220)
  $('answer').classList.toggle('long', answer.length > 14)
  $('answer').classList.toggle('very-long', answer.length > 85)
  $('answer').textContent = answer
  $('answer').lang = spanish ? 'en-US' : 'es-MX'
  $('roundNote').textContent = card ? '' : extra || ''
  $('extra').textContent = card ? extra || '' : ''
  $('translation').hidden = !answer
  $('translation').scrollTop = 0
  $('answerLabel').textContent = target ? 'Meaning in this sentence' : 'Translation'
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
  $('attempt').lang = $('answer').lang
  $('attempt').placeholder = target
    ? 'Type the meaning in English'
    : spanish
      ? 'Type the exact English translation'
      : 'Type the exact Spanish sentence'
  $('attempt').setAttribute('aria-label', $('attempt').placeholder)
  $('accents').hidden = !typing || spanish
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
              : 'No cards available. Check Stats for pending disputes or import more sentences in Base.',
            action: 'Check again',
          },
    )
    return
  }
  const reveal = feedback?.correct && card.key.from !== 'english' ? null : feedback
  display({
    label: card.context
      ? 'What does the underlined ' +
        (card.context.expression ? 'expression' : 'word') +
        ' mean here?'
      : 'Translate from memory',
    answer: reveal?.answer,
    extra: reveal?.translation,
    prompt: card.front,
    action: feedback ? (index + 1 === cards.length ? 'See results' : 'Next card') : 'Check answer',
    spoken: card.key.from === 'english' ? feedback?.answer : card.front,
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
  localStorage.setItem('repaso.settings', JSON.stringify({ size, exercise: from, focus }))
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
    if (from) query.set('from', from)
    if (first) query.set('first', first)
    if (focus.length) query.set('focus', focus.join(','))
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

for (const letter of 'áéíóúüñ') {
  const button = document.createElement('button')
  button.type = 'button'
  button.textContent = letter
  button.onmousedown = (event) => event.preventDefault()
  button.onclick = () => {
    if (saving) return
    const input = $('attempt')
    input.setRangeText(letter, input.selectionStart, input.selectionEnd, 'end')
    input.focus()
  }
  $('accents').append(button)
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
      ? 'Disputed card paused for LLM review.'
      : 'Disputed card paused. Review will start when Codex is available.'
    if (sourceSentence(card)) {
      const link = document.createElement('a')
      link.href = '#' + card.key.entry
      link.textContent = 'View Base entry'
      $('disputeStatus').append(' ', link)
    }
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

const documentList = $('focusDocuments')
const findDocument = $('findDocument')
let draftFocus, documentRequest
function updateFocusCount() {
  $('focusCount').textContent = draftFocus.size ? '(' + draftFocus.size + ')' : ''
  $('clearFocus').hidden = !draftFocus.size
}

function filterDocuments() {
  const fold = (text) => text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '')
  const query = fold(findDocument.value.trim())
  let visible = 0
  for (const label of documentList.children) {
    label.hidden = !fold(label.textContent).includes(query)
    if (!label.hidden) visible++
  }
  $('focusMessage').textContent = visible ? '' : 'No matching documents.'
}
findDocument.oninput = filterDocuments
findDocument.onkeydown = (event) => {
  if (event.key === 'Enter') event.preventDefault()
}
$('clearFocus').onclick = () => {
  draftFocus.clear()
  for (const input of documentList.querySelectorAll('input')) input.checked = false
  updateFocusCount()
}

async function loadDocuments() {
  documentRequest?.abort()
  documentRequest = new AbortController()
  const { signal } = documentRequest
  draftFocus = new Set(focus)
  updateFocusCount()
  documentList.replaceChildren()
  findDocument.value = ''
  findDocument.hidden = true
  $('focusMessage').textContent = 'Loading documents…'
  try {
    const documents = await request('documents', { signal })
    if (signal.aborted) return
    draftFocus = new Set(documents.filter((d) => draftFocus.has(d.id)).map((d) => d.id))
    updateFocusCount()
    documents.sort((a, b) => Number(draftFocus.has(b.id)) - Number(draftFocus.has(a.id)))
    for (const { id, title } of documents) {
      const label = document.createElement('label')
      const input = document.createElement('input')
      input.type = 'checkbox'
      input.value = id
      input.checked = draftFocus.has(id)
      input.onchange = () => {
        if (input.checked) draftFocus.add(id)
        else draftFocus.delete(id)
        updateFocusCount()
      }
      label.append(input, '#' + id + ' · ' + title)
      documentList.append(label)
    }
    findDocument.hidden = !documents.length
    $('focusMessage').textContent = documents.length ? '' : 'Import a document in Base to focus on it.'
  } catch (error) {
    if (!signal.aborted) $('focusMessage').textContent = 'Couldn’t load documents. Reopen settings to retry.'
  }
}

function showInstructions() {
  const context = $('from').value === 'context'
  $('meaningHelp').hidden = !context
  $('sentenceHelp').hidden = context
}
$('from').onchange = showInstructions
settingsButton.onclick = () => {
  $('from').value = from
  showInstructions()
  $('size').value = size
  loadDocuments()
  $('settingsDialog').showModal()
}
$('settingsDialog').querySelector('form').onsubmit = (event) => {
  event.preventDefault()
  $('settingsDialog').close()
  const changed = focus.length !== draftFocus.size || focus.some((id) => !draftFocus.has(id))
  if (changed || size !== Number($('size').value) || from !== $('from').value) {
    focus = [...draftFocus]
    from = $('from').value
    size = Number($('size').value)
    start()
  }
}

const retryReviews = $('retryReviews')
retryReviews.onclick = async () => {
  retryReviews.disabled = true
  try {
    const result = await request('dispute/retry', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ context: from === 'context' }),
    })
    retryReviews.hidden = true
    $('reviewNote').textContent = result.queued
      ? 'Reviews queued. Cards stay paused until the LLM decides.'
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
  $('statsTitle').textContent = from === 'context' ? 'Words in context' : 'Sentence recall'
  $('statsNote').textContent =
    from === 'context'
      ? 'Each meaning has its own schedule across examples. Sentence recall scores are separate.'
      : 'Each translation direction has its own schedule. Words in context scores are separate.'
  const table = dialog.querySelector('tbody')
  table.replaceChildren()
  $('summary').textContent = 'Loading…'
  dialog.showModal()
  try {
    const stats = await request('stats?context=' + (from === 'context'))
    if (stats.awaiting_review) {
      const count = stats.awaiting_review
      const failed = stats.failed_reviews
      $('reviewNote').textContent =
        count + (count === 1 ? ' card' : ' cards') + ' paused for LLM review.'
      if (failed) {
        $('reviewNote').textContent += ' ' + failed + (failed === 1 ? ' review' : ' reviews') + ' failed.'
        retryReviews.hidden = false
      }
    }
    const right = stats.correct
    const total = right + stats.missed
    $('summary').textContent = total
      ? Math.round((right * 100) / total) +
        '% correct across ' +
        total +
        (total === 1 ? ' review' : ' reviews')
      : 'Answer a card to start tracking your progress.'
    for (const [key, name] of Object.entries({
      cards: from === 'context' ? 'Meanings studied' : 'Cards studied',
      correct: 'Correct',
      missed: 'Missed',
      due: 'Due now',
    })) {
      const row = table.insertRow()
      row.insertCell().textContent = name
      row.insertCell().textContent = stats[key]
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
