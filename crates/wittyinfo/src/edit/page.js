// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
'use strict'

// The editor of `wittyinfo edit`, for version 2 files: skips, chapters, details and pictures, and the manifest itself
// for everything else. Every address is relative, so it carries the key in the page's own address. What a file says is
// only ever put on the page as text.

const SEG_TYPES = [
  ['intro', 'Intro'], ['recap', 'Recap'], ['credits', 'Credits'], ['preview', 'Preview'],
  ['postcredits', 'After the credits'], ['commercial', 'Advert break'], ['sponsor', 'Sponsor'], ['intermission', 'Intermission'],
  ['warning', 'Warning'], ['logo', 'Logo'], ['outtakes', 'Outtakes'], ['custom', 'Other part'],
]
const ACTIONS = [['', 'As usual'], ['button', 'Skip button'], ['auto', 'Skip by itself'], ['mark', 'Only mark it']]
const ROLES = ['poster', 'backdrop', 'logo', 'thumb', 'banner', 'clearart', 'disc', 'square', 'front', 'back', 'artist']

let state = null // what the program said last
let saved = null // the manifest as loaded
let draft = null // the manifest being changed
let tab = ''
let player = null // the video or audio element
let role = 'poster'
let busy = false
let pictureRound = 0

const $ = (id) => document.getElementById(id)
const copy = (v) => JSON.parse(JSON.stringify(v))

// h builds an element. Text children are text nodes: nothing from a file is read as HTML.
function h(name, props, ...children) {
  const el = document.createElement(name)
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v)
    else if (k === 'value') continue
    else if (k in el && typeof v === 'boolean') el[k] = v
    else el.setAttribute(k, v === true ? '' : v)
  }
  for (const c of children.flat(Infinity)) if (c != null && c !== false) el.append(c)
  if (props && props.value != null) el.value = props.value
  return el
}
let ids = 0
const uid = () => 'f' + (ids += 1)

// ---------------------------------------------------------------- times

function clock(sec) {
  const ms = Math.round(Math.max(0, sec) * 1000)
  const hh = Math.floor(ms / 3600000), m = Math.floor(ms / 60000) % 60, s = Math.floor(ms / 1000) % 60, f = ms % 1000
  const two = (n) => String(n).padStart(2, '0')
  let out = hh ? `${hh}:${two(m)}:${two(s)}` : `${m}:${two(s)}`
  if (f) out += ('.' + String(f).padStart(3, '0')).replace(/0+$/, '')
  return out
}
// readClock: seconds, null for nothing typed, NaN for nonsense.
function readClock(text) {
  const s = String(text).trim()
  if (!s) return null
  const parts = s.split(':')
  if (parts.length > 3 || !parts.every((p, i) => /^(\d+(\.\d*)?|\.\d+)$/.test(p) && (i === parts.length - 1 || !p.includes('.')) && (i === 0 || Number(p) < 60))) return NaN
  return parts.reduce((t, p) => t * 60 + Number(p), 0)
}
const secs = (v) => (typeof v === 'string' ? readClock(v) : v)
const now = () => (player ? Math.round(player.currentTime * 1000) / 1000 : 0)
const play = (t) => { if (player) { player.currentTime = Math.max(0, t); player.play().catch(() => say('This browser can’t play it.')) } }
const audioFile = () => state.format === 'wittyaudio'

// ---------------------------------------------------------------- the draft

// put sets a field, or takes it out when it is left empty.
function put(obj, key, value) {
  if (value === '' || value == null || Number.isNaN(value) || (Array.isArray(value) && value.length === 0)) delete obj[key]
  else obj[key] = value
}
const list = (key) => draft[key] || []
function newId(prefix) {
  const taken = new Set([...list('segments'), ...list('chapters')].map((x) => x.id))
  let n = 1
  while (taken.has(prefix + n)) n += 1
  return prefix + n
}
function add(key, item) { (draft[key] ||= []).push(item); render() }
function removeAt(key, i) {
  draft[key].splice(i, 1)
  if (!draft[key].length) delete draft[key]
  render()
}
// cleaned is the manifest as it is sent: without the sections left empty.
function cleaned(m) {
  const out = copy(m)
  const empty = (v) => v && typeof v === 'object' && Object.keys(v).length === 0
  for (const key of ['details', 'absent']) if (empty(out[key])) delete out[key]
  return out
}
const dirty = () => !!draft && JSON.stringify(cleaned(draft)) !== JSON.stringify(cleaned(saved))

// ---------------------------------------------------------------- talking to the program

function say(text) { $('said').textContent = text }
const problemWords = (p) => (p.where ? `${p.where}: ${p.what}` : p.what)
function showProblems(error, problems) {
  const box = $('problems')
  box.replaceChildren()
  if (error) box.append(h('p', {}, error))
  if (problems?.length) box.append(h('ul', {}, problems.slice(0, 8).map((p) => h('li', {}, problemWords(p)))))
}
async function call(method, path, body) {
  const r = await fetch(path, { method, body, cache: 'no-store' })
  const data = await r.json().catch(() => null)
  if (!r.ok || !data) {
    const e = new Error(data?.error || `The program answered ${r.status}.`)
    e.problems = data?.problems
    throw e
  }
  return data
}
// took takes in what the program answers. keep: after a picture change, what is being edited stays.
function took(answer, keep) {
  state = answer
  pictureRound += 1
  saved = copy(answer.info || { format: answer.format, version: answer.version, scope: answer.scope })
  if (keep && draft) {
    if (saved.pictures) draft.pictures = copy(saved.pictures)
    else delete draft.pictures
  } else {
    draft = copy(saved)
  }
}
async function run(what, done, keep = true) {
  if (busy) return false
  busy = true
  showProblems('')
  try {
    took(await what(), keep)
    say(done)
    return true
  } catch (e) {
    showProblems(e.message, e.problems)
    return false
  } finally {
    busy = false
    render()
  }
}
function save() {
  if (dirty()) run(() => call('PUT', 'api/info', JSON.stringify({ info: cleaned(draft) })), 'Saved beside the file.', false)
}

// ---------------------------------------------------------------- controls

function field(label, control) {
  const id = control.id || (control.id = uid())
  return h('div', { class: 'field' }, h('label', { for: id }, label), control)
}
function select(label, options, value, onchange) {
  const all = !value || options.some(([v]) => v === value) ? options : [...options, [value, value]]
  return h('select', { 'aria-label': label, value: value ?? '', onchange: (e) => onchange(e.target.value) }, all.map(([v, l]) => h('option', { value: v }, l)))
}
// text: an input bound to a field of an object.
function text(label, obj, key, props = {}) {
  return h(props.rows ? 'textarea' : 'input', {
    'aria-label': label, value: obj[key] ?? '', ...props,
    oninput: (e) => { put(obj, key, e.target.value); changed() },
  })
}
// time: typed as m:ss or seconds. blank: it may be left empty.
function time(label, obj, key, blank) {
  const value = secs(obj[key])
  return h('input', {
    class: 'time', 'aria-label': label, inputmode: 'decimal', placeholder: blank ? 'the end' : '0:00',
    value: value == null ? '' : clock(value),
    onchange: (e) => {
      const v = readClock(e.target.value)
      const bad = Number.isNaN(v) || (v == null && !blank)
      e.target.setAttribute('aria-invalid', String(bad))
      if (bad) return
      put(obj, key, v)
      e.target.value = v == null ? '' : clock(v)
      changed()
    },
  })
}
function button(label, onclick, props = {}) { return h('button', { type: 'button', onclick, ...props }, label) }
function fileButton(label, accept, onfile) {
  return h('label', { class: 'button' }, label, h('input', {
    type: 'file', accept, onchange: (e) => { const f = e.target.files[0]; e.target.value = ''; if (f) onfile(f) },
  }))
}
function mark(obj, key, label) {
  return player && button(label, () => { obj[key] = now(); render() }, { title: 'Use the time playing' })
}
function makePlayer() {
  if (!state.mediaName) return
  player = h(state.song ? 'audio' : 'video', { src: 'api/media', controls: true, preload: 'metadata' })
  $('preview').replaceChildren(player)
  $('preview').hidden = false
}

// ---------------------------------------------------------------- the tabs

const panels = {
  skips() {
    const absent = new Set(list('absent'))
    return [
      h('ul', { class: 'list' }, list('segments').map((s, i) => h('li', { class: 'item' },
        select('Kind', SEG_TYPES, s.type, (v) => { s.type = v; changed() }),
        time('Start', s, 'start'), mark(s, 'start', 'Start here'),
        time('End', s, 'end', true), mark(s, 'end', 'End here'),
        h('span', { class: 'wide' }, text('Label', s, 'label', { maxlength: 200, placeholder: 'Label' })),
        select('What the player does', ACTIONS, s.action, (v) => { put(s, 'action', v); changed() }),
        player && button('Play', () => play(secs(s.start) || 0)),
        button('Remove', () => removeAt('segments', i), { class: 'danger' })))),
      h('div', { class: 'add' }, button(player ? 'Add at the time playing' : 'Add a part', () => add('segments', { id: newId('s'), type: 'intro', start: now() }))),
      h('fieldset', {}, h('legend', {}, 'This one has no'), SEG_TYPES.slice(0, 6).map(([v, l]) => h('label', { class: 'check' },
        h('input', {
          type: 'checkbox', checked: absent.has(v),
          onchange: (e) => { if (e.target.checked) absent.add(v); else absent.delete(v); put(draft, 'absent', [...absent]); changed() },
        }), l))),
    ]
  },
  chapters() {
    return [
      h('ul', { class: 'list' }, list('chapters').map((c, i) => h('li', { class: 'item' },
        time('Start', c, 'start'), mark(c, 'start', 'Start here'),
        h('span', { class: 'wide' }, text('Title', c, 'title', { maxlength: 200, placeholder: 'Title' })),
        player && button('Play', () => play(secs(c.start) || 0)),
        button('Remove', () => removeAt('chapters', i), { class: 'danger' })))),
      h('div', { class: 'add' },
        button(player ? 'Add at the time playing' : 'Add a chapter', () => add('chapters', { id: newId('c'), title: `Chapter ${list('chapters').length + 1}`, start: now() })),
        state.chapters?.length && !list('chapters').length && button('Copy the video’s own chapters', () => {
          draft.chapters = state.chapters.map((c, i) => ({ id: `c${i + 1}`, title: c.title || `Chapter ${i + 1}`, start: c.start }))
          render()
        })),
    ]
  },
  details() {
    const d = (draft.details ||= {})
    const line = (label, key, props = {}) => field(label, text(label, d, key, { maxlength: 200, ...props }))
    const year = field('Year', h('input', {
      'aria-label': 'Year', inputmode: 'numeric', value: d.year ?? '',
      oninput: (e) => { const n = Number(e.target.value); put(d, 'year', Number.isInteger(n) && n > 0 ? n : null); changed() },
    }))
    const words = (label, key) => field(`${label} (separated by commas)`, h('input', {
      'aria-label': label, value: (d[key] || []).join(', '),
      onchange: (e) => { put(d, key, e.target.value.split(',').map((x) => x.trim()).filter(Boolean)); changed() },
    }))
    return audioFile()
      ? [line('Title', 'title'), words('Artists', 'artists'), line('Album', 'album'), line('Album artist', 'albumArtist'), year, words('Genres', 'genres')]
      : [line('Title', 'title'), line('Title to sort by', 'sortTitle'), year, line('Overview', 'overview', { rows: 5, maxlength: 20000 }),
        line('Tagline', 'tagline'), words('Genres', 'genres'), line('Content rating', 'contentRating'), words('Studios', 'studios')]
  },
  pictures() {
    const shown = list('pictures')
    return [
      h('ul', { class: 'pictures list' }, shown.map((p, i) => {
        const first = shown.findIndex((x) => x.role === p.role) === i
        return h('li', { class: 'picture' }, h('strong', {}, first ? p.role : `${p.role}, another`),
          h('img', { src: `api/files/${encodeURI(p.file)}?v=${pictureRound}`, alt: `${p.role}: ${p.file}` }),
          h('div', { class: 'row' },
            !first && button('Show first', () => run(() => call('PUT', `api/images/${p.role}?first=${encodeURIComponent(p.file)}`, ''), 'Changed.')),
            button('Remove', () => run(() => call('DELETE', `api/images/${p.role}?name=${encodeURIComponent(p.file)}`), 'Removed.'), { class: 'danger' })))
      })),
      h('div', { class: 'add' },
        select('What the picture is', ROLES.map((r) => [r, r]), role, (v) => { role = v }),
        fileButton('Add a picture…', 'image/jpeg,image/png,image/webp', (f) => run(() => call('PUT', `api/images/${role}?add=1`, f), 'Added.'))),
      h('p', { class: 'hint' }, 'Pictures are saved into the file at once.'),
    ]
  },
  file() {
    const facts = [['Where', state.path], ['Format', `.${state.format}, version ${saved.version || state.version}`]]
    const cut = saved.cuts?.[0]
    if (cut) {
      const fit = { exact: 'this very file', 'same-cut': 'the same cut', 'other-cut': 'another cut', unchecked: 'not checked' }[state.match?.result]
      facts.push(['Made for', `${clock(secs(cut.duration))} long${fit ? ' · ' + fit : ''}`])
    }
    const whole = h('textarea', {
      'aria-label': 'The manifest', rows: 18, spellcheck: 'false', value: JSON.stringify(draft, null, 2),
      onchange: (e) => {
        let v = null
        try { v = JSON.parse(e.target.value) } catch { v = null }
        const bad = !v || typeof v !== 'object' || Array.isArray(v)
        e.target.setAttribute('aria-invalid', String(bad))
        if (!bad) { draft = v; changed() }
      },
    })
    return [
      state.newer && h('p', { class: 'warn' }, `This file follows a newer version of the format than this program knows (${state.version}). What it doesn’t know is kept when it is saved.`),
      h('dl', {}, facts.map(([k, v]) => [h('dt', {}, k), h('dd', {}, v)])),
      field('Everything in the file (content filters, playback, lyrics and the rest are changed here)', whole),
      h('div', { class: 'add' },
        state.info && h('a', { class: 'button', href: 'api/export', download: '' }, 'Export'),
        fileButton('Import…', '.wittyinfo,.wittyaudio,.json', (f) => {
          if (dirty() && !confirm('Importing replaces what you have changed and not saved. Go on?')) return
          run(() => call('POST', 'api/import', f), 'Imported.', false)
        }),
        state.fileFound && button('Remove this file', () => {
          if (confirm('Remove the file? A copy is kept with .bak on the end.')) run(() => call('DELETE', 'api/info'), 'Removed. A copy was kept with .bak on the end.', false)
        }, { class: 'danger' })),
    ]
  },
}

// ---------------------------------------------------------------- drawing

const tabNames = () => (audioFile()
  ? [['details', 'Details'], ['chapters', 'Chapters'], ['pictures', 'Pictures'], ['file', 'File']]
  : [['skips', 'Skips'], ['chapters', 'Chapters'], ['details', 'Details'], ['pictures', 'Pictures'], ['file', 'File']])

function drawTabs() {
  if (!tabNames().some(([k]) => k === tab)) tab = tabNames()[0][0]
  $('tabs').replaceChildren(...tabNames().map(([k, l]) => h('button', {
    type: 'button', role: 'tab', 'aria-selected': String(k === tab), 'data-key': `tab-${k}`, onclick: () => { tab = k; render(`tab-${k}`) },
  }, l)))
}
function changed() {
  $('status').textContent = [state.fileFound ? 'Beside the file' : 'Not saved yet', dirty() ? 'Changed' : ''].filter(Boolean).join(' · ')
  $('save').disabled = busy || !dirty()
  $('undo').hidden = !dirty()
}
function drawHeader() {
  const name = state.path.split(/[\\/]/).pop()
  $('name').textContent = name
  document.title = `${name} · wittyinfo editor`
  $('intro').textContent = (state.mediaName ? `For ${state.mediaName}. ` : 'No video or song found beside it, so there is no preview. ') +
    'Saving writes the file straight away; the old one is never left half-written.'
  const notices = []
  if (state.match && !state.match.usable) notices.push(h('p', { class: 'warn' }, `Made for another cut. ${state.match.message}`))
  if (state.fileError) notices.push(h('p', { class: 'warn' }, `The file can’t be used: ${state.fileError}. Saving here replaces it; the old one is kept with .bak on the end.`))
  else if (state.problems?.length) notices.push(h('div', { class: 'warn' }, 'Kept but not used:', h('ul', {}, state.problems.slice(0, 8).map((p) => h('li', {}, problemWords(p))))))
  if (state.probeSaid) notices.push(h('p', { class: 'warn' }, `The length isn’t known from here: ${state.probeSaid}`))
  $('notices').replaceChildren(...notices)
}
// render draws everything again, and puts the focus back where it was (or on focusKey).
function render(focusKey) {
  if (!draft) return
  const label = document.activeElement?.getAttribute?.('aria-label')
  drawHeader()
  drawTabs()
  const panel = $('panel')
  panel.replaceChildren(...[panels[tab]()].flat(Infinity).filter((x) => x instanceof Node))
  changed()
  if (focusKey) document.querySelector(`[data-key="${CSS.escape(focusKey)}"]`)?.focus()
  else if (label) panel.querySelector(`[aria-label="${CSS.escape(label)}"]`)?.focus()
}

$('save').addEventListener('click', save)
$('undo').addEventListener('click', () => { draft = copy(saved); showProblems(''); render() })
addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
    e.preventDefault()
    document.activeElement?.dispatchEvent(new Event('change', { bubbles: true }))
    save()
  }
})
addEventListener('beforeunload', (e) => { if (dirty()) e.preventDefault() })

call('GET', 'api/info').then((answer) => {
  took(answer)
  makePlayer()
  render()
}).catch((e) => {
  $('intro').textContent = 'The file could not be read.'
  showProblems(`${e.message} Open the address the wittyinfo program printed, key and all.`)
})
