const $ = (s) => document.querySelector(s)
const dimensions = {
  reuse: 'Reusability',
  nonobvious: 'Non-obviousness',
  production: 'Production value',
  frequency: 'General frequency',
  grammar: 'Grammatical value',
}
const fieldsFor = (item) =>
  item.kind === 'expression' ? { nonobvious: 'Non-obviousness' } : dimensions
const expressionGuide =
  'Can you infer the meaning by reading the words in order? 0 means fully predictable. 100 means the meaning cannot be inferred.'
const canRate = (item) => item.kind === 'expression' || item.kind === 'grammar'

export function filters(refresh) {
  $('#minimum').oninput = () => {
    $('#threshold').value = $('#minimum').value
  }
  function apply() {
    for (const el of $('#filters').querySelectorAll('input:not(#flagged)')) {
      el.disabled = $('#flagged').checked
    }
    refresh()
  }
  $('#filters').onchange = apply
  $('#reset-filters').onclick = () => {
    $('#filters').reset()
    $('#threshold').value = 0
    apply()
  }
}
export function query() {
  if ($('#flagged').checked) return { flagged: true }
  return {
    min_value: $('#minimum').value,
    show_forms: $('#show-forms').checked,
    show_instances: $('#show-instances').checked,
  }
}

export function inflections(item, path, href, esc) {
  const forms = item.inflections
  if (!forms?.length) return ''
  const selected = item.selected?.id
  const cell = (f) =>
    !f.id
      ? `<span class="unattested" title="Dictionary form · no saved entry">${esc(f.text)}</span>`
      : `<a class="inflection" ${f.id === selected ? 'aria-current="true"' : ''}
       href="${href(f.id, path.slice(0, -1))}">${esc(f.text)}</a>`
  const genders = [...new Set(forms.map((f) => f.gender))]
  const numbers = ['Singular', 'Plural', 'Other'].filter((n) => forms.some((f) => f.number === n))
  return `<section class="block mood"><h2>Word forms</h2><div class="rows tableWrap">
    <table aria-label="Word forms"><thead><tr><th>Gender</th>${numbers.map((n) => `<th>${n}</th>`).join('')}</tr></thead>
    <tbody>${genders
      .map(
        (g) =>
          `<tr><th scope="row">${g}</th>${numbers
            .map(
              (n) =>
                `<td lang="es-MX">${
                  forms
                    .filter((f) => f.gender === g && f.number === n)
                    .map(cell)
                    .join(' / ') || '—'
                }</td>`,
            )
            .join('')}</tr>`,
      )
      .join('')}</tbody></table></div></section>`
}

export function learning(item, esc, codex) {
  const info = item.learning
  if (!info) return ''
  const stats = item.statistics
  const ratings = Object.entries(fieldsFor(item))
    .map(([k, label]) => {
      const value = info.ratings[k]
      if (value == null) return ''
      return `<div class="metric"><span>${label}${info.overrides[k] != null ? ' *' : ''}</span>
     <meter min="0" max="100" value="${value}"></meter><b>${value}</b></div>`
    })
    .join('')
  const counts = Object.entries({
    Occurrences: stats.occurrences,
    Sentences: stats.sentences,
    Documents: stats.documents,
    'Containing expressions': stats.expressions,
    Constituents: stats.constituents,
    'Per million words': +stats.per_million.toFixed(1),
  })
    .map(([k, v]) => `<div><dt>${k}</dt><dd>${v.toLocaleString()}</dd></div>`)
    .join('')
  const history = info.history
    .map((h) => {
      const changes = Object.keys(h.current).filter(
        (k) => k !== 'revision' && JSON.stringify(h.previous[k]) !== JSON.stringify(h.current[k]),
      )
      return `<p>${esc(h.changed)} UTC · ${esc(h.reviewer || 'Unspecified editor')}<br>${changes
        .map((k) =>
          esc(k + ' · ' + JSON.stringify(h.previous[k]) + ' → ' + JSON.stringify(h.current[k])),
        )
        .join('<br>')}</p>`
    })
    .join('')
  const task = item.kind === 'expression' ? 'expression-value' : 'grammar-value'
  const actions =
    !codex || info.class || info.family || !canRate(item)
      ? ''
      : [task, ...(item.kind === 'expression' ? ['expression-pattern'] : [])]
          .map((name) => {
            const record = info.assessments.find((x) => x.task === name)
            const label = name === task ? 'Assess value' : 'Suggest pattern'
            if (record?.state === 'done')
              return name === task
                ? ''
                : `<span>Suggested pattern · ${esc(record.answer || 'None')}</span>`
            if (['queued', 'running'].includes(record?.state))
              return `<span data-wait>${label} · ${record.state}</span>`
            return `<button data-assess="${name}" title="${esc(record?.error)}">${record ? 'Retry · ' : ''}${label} with Sol</button>`
          })
          .join('')
  const model = info.assessments.find((a) => a.task === task && a.state === 'done')
  const manual = Object.keys(fieldsFor(item)).filter((key) => info.overrides[key] != null).length
  let method = 'Local estimate'
  if (info.included) method = 'Included vocabulary'
  else if (info.score == null) method = ''
  else if (manual === Object.keys(fieldsFor(item)).length) method = 'Editorial rating'
  else if (info.machine && model) method = `${esc(model.model)} · ${esc(model.version)}`
  const value = info.score == null ? 'Unscored' : `${info.score} / 100`
  const pattern = info.pattern || info.construction
  return `<details id="learning" class="learning">
    <summary><span>Learning value</span><b>${value}</b><span class="method">${method}</span></summary>
    ${item.kind === 'expression' ? '<p>' + expressionGuide + '</p>' : ''}
    <div class="scoreGrid">${ratings ? `<div>${ratings}</div>` : ''}<dl>${counts}</dl></div>
    ${canRate(item) && manual ? '<p>* Editorial rating.</p>' : ''}
    ${info.class ? `<p>${esc(info.class)} · ${info.components.map(esc).join(' + ')}</p>` : ''}
    ${pattern ? `<p>Construction · <strong lang="es-MX">${esc(pattern)}</strong></p>` : ''}
    ${info.notes ? `<p>${esc(info.notes)}</p>` : ''}
    ${history ? `<details><summary>Edit history (${info.history.length})</summary>${history}</details>` : ''}
    <div class="reviewActions"><button data-review="${item.id}">Edit #${item.id}</button>
      ${item.selected?.learning ? `<button data-review="${item.selected.id}">Edit ${esc(item.selected.text)}</button>` : ''}
      ${actions}</div>
    ${actions.includes('data-assess') ? '<p>Sol uses metered Codex credits.</p>' : ''}
  </details>`
}

export function review(item, esc, api, saved) {
  const info = item.learning
  const modal = $('#modal')
  const scores = Object.entries(fieldsFor(item))
    .map(
      ([key, label]) =>
        `<label>${label}<input name="${key}" type="number" min="0" max="100" value="${info.overrides[key] ?? ''}" placeholder="${(info.machine || info.local)[key] ?? '—'}"></label>`,
    )
    .join('')
  $('#fields').innerHTML =
    `<div class="bar"><h2>Edit · ${esc(item.text)}</h2><button type="button" class="btn">Close</button></div>
    <label>English meaning<input name="meaning" value="${esc(item.meaning)}"></label>
    ${
      canRate(item)
        ? `<details open><summary>Ratings · 0 to 100</summary>
    <p>${item.kind === 'expression' ? expressionGuide : 'A total needs all five ratings.'} Blank fields use available estimates.</p>
    <div class="editScores">${scores}</div></details>`
        : ''
    }
    <label>Editorial notes<textarea name="notes" rows="2">${esc(info.notes)}</textarea></label>
    <label>Editor <small>Optional</small><input name="reviewer"></label>
    <details><summary>Relationships</summary>
    ${item.kind === 'word' ? `<label>Headword ID <small>Blank for automatic, 0 for a separate sense</small><input name="canonical" type="number" min="0" value="${info.canonical ?? ''}" placeholder="${info.inferred ?? ''}"></label>` : ''}
    ${item.kind === 'expression' ? `<label>Construction pattern<input name="pattern" value="${esc(info.pattern)}" placeholder="${esc(info.construction || 'desde + fecha')}"></label>` : ''}
    <label>Merge into entry ID <small>Blank to undo</small><input name="merge_into" type="number" min="1" value="${info.merged ?? ''}"></label>
    <p>Merging redirects the duplicate to another entry of the same type. Existing links and history stay intact.</p></details>`
  $('#error').textContent = ''
  $('#submit').textContent = 'Save changes'
  $('#submit').disabled = false
  $('#cancel').onclick = $('#fields button').onclick = modal.oncancel = () => modal.close()
  $('#form').onsubmit = async (e) => {
    e.preventDefault()
    const data = Object.fromEntries(new FormData(e.target))
    const overrides = {}
    for (const key of Object.keys(fieldsFor(item)))
      if (key in data && data[key] !== '') overrides[key] = Number(data[key])
    const body = {
      id: item.id,
      revision: info.revision,
      reviewer: data.reviewer,
      notes: data.notes,
      ...(canRate(item) ? { overrides } : {}),
    }
    if (data.meaning !== item.meaning) body.meaning = data.meaning
    if (data.pattern != null) body.pattern = data.pattern
    if (data.canonical != null && data.canonical !== String(info.canonical ?? ''))
      body.canonical = data.canonical === '' ? -1 : Number(data.canonical)
    if (data.merge_into !== String(info.merged ?? '')) body.merge_into = Number(data.merge_into)
    $('#submit').disabled = true
    try {
      await api('review', body)
      modal.close()
      await saved()
    } catch (err) {
      $('#error').textContent = err.message
    } finally {
      $('#submit').disabled = false
    }
  }
  modal.showModal()
}
