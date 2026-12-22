// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
'use strict'

// The editor of `wittyinfo edit`. Every address is relative, so it carries the key in the page's own address. What a
// file says is only ever put on the page as text.

const SEG_TYPES = [
  ['intro', 'Intro'], ['recap', 'Recap'], ['credits', 'Credits'], ['preview', 'Preview'],
  ['postcredits', 'After the credits'], ['commercial', 'Advert break'], ['custom', 'Other part'],
]
const ACTIONS = [['button', 'Skip button'], ['auto', 'Skip by itself'], ['mark', 'Only mark it']]
const CATEGORIES = [
  ['violence', 'Violence'], ['language', 'Strong language'], ['nudity', 'Nudity'], ['sex', 'Sex'], ['drugs', 'Drugs'],
  ['frightening', 'Frightening scenes'], ['flashing', 'Flashing lights'], ['discrimination', 'Discrimination'], ['other', 'Other'],
]
const LANGUAGES = ('aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy da de dv dz ee el en ' +
  'eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja jv ka kg ki kj kk ' +
  'kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om ' +
  'or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl sm sn so sq sr ss st su sv sw ta te tg th ti tk tl tn to tr ts tt ' +
  'tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu ast ceb cmn fil gsw haw hmn kab mni nan nds sco tlh yue wuu ' +
  'en-GB en-US es-419 es-ES fr-CA pt-BR pt-PT zh-Hans zh-Hant sr-Latn sr-Cyrl').split(' ')
const FRAME = 1 / 24

let state = null // what the program said last
let saved = null // the manifest as loaded
let draft = null // the manifest being changed
let tab = ''
let pick = null // {list, index}
let player = null // the video or audio element
let cursor = 0 // the next lyric line to time
let translating = ''
let zoom = 1
let addType = 'intro'
let busy = false
let pictureRound = 0

const $ = (id) => document.getElementById(id)
const round3 = (v) => Math.round(v * 1000) / 1000
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v))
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
const duration = () => state.durationSec || (player && Number.isFinite(player.duration) ? player.duration : 0)
const now = () => (player ? player.currentTime : 0)
const seek = (t) => { if (player) player.currentTime = Math.max(0, t) }
const play = () => { if (player) player.play().catch(() => say('This browser can’t play it.')) }

// ---------------------------------------------------------------- the draft

// put sets a field, or takes it out when it is left empty.
function put(obj, key, value) {
  if (value === '' || value == null || Number.isNaN(value) || (Array.isArray(value) && value.length === 0)) delete obj[key]
  else obj[key] = value
}
const sub = (obj, key) => (obj[key] ||= {})
const list = (key) => draft[key] || []
const newId = (prefix) => `${prefix}-${Math.floor(Math.random() * 0xffffffff).toString(16).padStart(8, '0')}`
function ensureIds() {
  for (const [key, prefix] of [['segments', 'seg'], ['scenes', 'scene'], ['filters', 'filter']]) for (const x of list(key)) x.id ||= newId(prefix)
}
function add(key, item) {
  (draft[key] ||= []).push(item)
  pick = { list: key, index: draft[key].length - 1 }
  changedAll()
}
function removeAt(key, i) {
  const [gone] = draft[key].splice(i, 1)
  for (const tr of Object.values(draft.translations || {})) if (tr[key]) delete tr[key][gone.id]
  if (!draft[key].length) delete draft[key]
  pick = null
  changedAll()
}

// cleaned is the manifest as it is sent: without the sections left empty.
function cleaned(m) {
  const out = copy(m)
  const empty = (v) => v && typeof v === 'object' && !Array.isArray(v) && Object.keys(v).length === 0
  if (out.audio?.loudness && empty(out.audio.loudness)) delete out.audio.loudness
  if (out.audio?.lyrics && empty(out.audio.lyrics)) delete out.audio.lyrics
  for (const tr of Object.values(out.translations || {})) {
    for (const kind of ['segments', 'scenes', 'filters']) {
      for (const [id, part] of Object.entries(tr[kind] || {})) if (empty(part)) delete tr[kind][id]
      if (empty(tr[kind])) delete tr[kind]
    }
    if (empty(tr.metadata)) delete tr.metadata
    if (tr.lyrics && !(tr.lyrics.lines || []).some((l) => l.text)) delete tr.lyrics
  }
  for (const [lang, tr] of Object.entries(out.translations || {})) if (empty(tr)) delete out.translations[lang]
  for (const key of ['metadata', 'playback', 'audio', 'translations']) if (empty(out[key])) delete out[key]
  return out
}
const dirty = () => !!draft && JSON.stringify(cleaned(draft)) !== JSON.stringify(cleaned(saved))

// ---------------------------------------------------------------- talking to the program

function say(text) { $('said').textContent = text }

function problemWords(p) {
  const m = /^(segments|scenes|filters)\[(\d+)\]\.?(\w*)$/.exec(p.where)
  if (!m) return p.where ? `${p.where}: ${p.what}` : p.what
  const noun = { segments: 'Part', scenes: 'Scene', filters: 'Filter' }[m[1]]
  return `${noun} ${Number(m[2]) + 1}${m[3] ? `, ${m[3]}` : ''}: ${p.what}`
}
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

// A file that isn't there yet; the program adds the season and which video it is when it saves.
const skeleton = (s) => ({ format: s.format, version: s.version, scope: s.scope })

// took takes in what the program answers. keep: after a picture or subtitle change, what is being edited stays.
function took(answer, keep) {
  state = answer
  pictureRound += 1
  saved = copy(answer.info || skeleton(answer))
  if (keep && draft) {
    for (const key of ['artwork', 'subtitles']) {
      if (saved[key]) draft[key] = copy(saved[key])
      else delete draft[key]
    }
  } else {
    draft = copy(saved)
    pick = null
  }
}

async function run(what, done) {
  if (busy) return false
  busy = true
  showProblems('')
  try {
    took(await what(), true)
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

async function save() {
  if (!dirty() || busy) return
  busy = true
  showProblems('')
  try {
    const answer = await call('PUT', 'api/info', JSON.stringify({ info: cleaned(draft) }))
    const keep = pick
    took(answer)
    pick = keep
    say('Saved beside the file.')
  } catch (e) {
    showProblems(e.message, e.problems)
    say('Not saved.')
  } finally {
    busy = false
    render()
  }
}

// ---------------------------------------------------------------- controls

function field(label, control, hint) {
  const id = control.id || (control.id = uid())
  const note = hint && h('span', { class: 'hint', id: id + 'h' }, hint)
  if (note) control.setAttribute('aria-describedby', note.id)
  return h('div', { class: 'field' }, h('label', { for: id }, label), control, note)
}
function select(label, options, value, onchange) {
  return h('select', { 'aria-label': label, value: value ?? '', onchange: (e) => onchange(e.target.value) }, options.map(([v, l]) => h('option', { value: v }, l)))
}
// text: an input bound to a field of an object.
function text(label, obj, key, max, props = {}) {
  return h(props.rows ? 'textarea' : 'input', {
    'aria-label': label, maxlength: max, value: obj[key] ?? '', ...props,
    oninput: (e) => { put(obj, key, e.target.value); changed() },
  })
}
// number: a number typed; what isn't one is marked and left out.
function number(label, obj, key, props = {}) {
  return h('input', {
    'aria-label': label, inputmode: 'decimal', value: obj[key] ?? '', ...props,
    oninput: (e) => {
      const s = e.target.value.trim(), n = Number(s)
      e.target.setAttribute('aria-invalid', String(s !== '' && !Number.isFinite(n)))
      put(obj, key, s === '' || !Number.isFinite(n) ? null : n)
      changed()
    },
  })
}
function words(label, obj, key) {
  return h('input', {
    'aria-label': label, value: (obj[key] || []).join(', '),
    onchange: (e) => { put(obj, key, e.target.value.split(',').map((x) => x.trim()).filter(Boolean).slice(0, 50)); changed() },
  })
}
function check(label, on, onchange) {
  return h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: !!on, onchange: (e) => onchange(e.target.checked) }), label)
}
// time: typed as m:ss or seconds. blank: it may be left empty.
function time(label, obj, key, blank, placeholder) {
  const value = secs(obj[key])
  return h('input', {
    class: 'time', 'aria-label': label, inputmode: 'decimal', placeholder: placeholder || '0:00', value: value == null ? '' : clock(value),
    onchange: (e) => {
      const v = readClock(e.target.value)
      const bad = Number.isNaN(v) || (v == null && !blank)
      e.target.setAttribute('aria-invalid', String(bad))
      if (bad) return
      put(obj, key, v == null ? null : round3(v))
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

let names = null
try { names = new Intl.DisplayNames(['en'], { type: 'language', fallback: 'code' }) } catch { names = null }
const langName = (tag) => { try { const n = names?.of(tag); return n && n !== tag ? `${n} (${tag})` : tag } catch { return tag } }
const isTag = (t) => /^[A-Za-z]{2,8}([-_][A-Za-z0-9]{1,8})*$/.test(t) && t.length <= 35 && !(t.length > 3 && !/[-_]/.test(t))

// language: every language by name, and any code typed by hand.
function language(label, value, onchange, id) {
  const known = LANGUAGES.map((c) => [c, langName(c)]).sort((a, b) => a[1].localeCompare(b[1]))
  if (value && !LANGUAGES.includes(value)) known.unshift([value, langName(value)])
  const s = select(label, [['', 'Not said'], ...known], value, onchange)
  if (id) s.id = id
  const typed = h('input', {
    'aria-label': `${label}: a code typed by hand`, placeholder: 'or a code: de-AT, yue', size: 18,
    onchange: (e) => {
      const t = e.target.value.trim()
      e.target.setAttribute('aria-invalid', String(t !== '' && !isTag(t)))
      if (isTag(t)) onchange(t)
    },
  })
  return h('span', { class: 'row' }, s, typed)
}
function languageField(label, value, onchange) {
  const id = uid()
  return h('div', { class: 'field' }, h('label', { for: id }, label), language(label, value, onchange, id))
}

// ---------------------------------------------------------------- what is changed

// changed: after typing, without drawing the panel again (the focus stays where it is).
function changed() {
  drawStatus()
  drawTimeline()
  drawSkip()
}
function changedAll() { render() }

// ---------------------------------------------------------------- preview

function makePlayer() {
  if (player || !state.mediaName) return
  const box = $('preview')
  player = h(state.song ? 'audio' : 'video', { src: 'api/media', controls: true, preload: 'metadata', 'aria-label': state.mediaName })
  player.addEventListener('timeupdate', onTime)
  player.addEventListener('seeked', onTime)
  player.addEventListener('loadedmetadata', () => drawTimeline())
  player.addEventListener('error', () => box.append(h('p', { class: 'muted' }, 'This browser can’t play it. Times can still be typed.')))
  box.append(player, h('button', { type: 'button', id: 'skip', class: 'skip-now', hidden: true }))
  box.hidden = false
}
function onTime() {
  drawSkip()
  const c = $('clock')
  if (c) c.textContent = clock(now())
  drawPlayhead()
}
// The skip button the player would show for the parts as they are now, saved or not.
function drawSkip() {
  const b = $('skip')
  if (!b) return
  const t = now(), end = duration()
  const s = list('segments').find((x) => (x.action || (x.type === 'postcredits' ? 'mark' : 'button')) !== 'mark' && t >= secs(x.start) && t < (secs(x.end) ?? end))
  b.hidden = !s
  if (!s) return
  const scene = list('segments').find((x) => x.type === 'postcredits' && secs(x.start) > t)
  const to = s.type === 'credits' && scene ? secs(scene.start) : (secs(s.end) ?? end)
  b.textContent = s.label ? `Skip ${s.label} ›` : `Skip ${(SEG_TYPES.find((x) => x[0] === s.type)?.[1] || s.type).toLowerCase()} ›`
  b.onclick = () => seek(to)
}

// ---------------------------------------------------------------- the timeline

const TIMED = ['skips', 'scenes', 'filters']
const reach = () => {
  const ends = [...list('segments'), ...list('scenes'), ...list('filters')].map((x) => secs(x.end) ?? secs(x.start) ?? 0)
  return duration() || Math.max(600, ...ends.map((e) => e * 1.1))
}
const percent = (t) => clamp((t / reach()) * 100, 0, 100) + '%'

function rangeName(key, i) {
  const x = draft[key][i]
  if (key === 'segments') return x.label || SEG_TYPES.find((s) => s[0] === x.type)?.[1] || x.type
  if (key === 'scenes') return x.title || `Scene ${i + 1}`
  return x.label || CATEGORIES.find((s) => s[0] === x.category)?.[1] || x.category
}

// move changes a range's start, end or both by delta seconds, kept inside the video.
function move(key, i, edge, delta, from) {
  const x = draft[key][i], o = from || x, max = duration() || 604800
  const start = secs(o.start) ?? 0
  let end = secs(o.end)
  if (key === 'scenes') { x.start = round3(clamp(start + delta, 0, max)); return }
  if (edge === 'start') x.start = round3(clamp(start + delta, 0, (end ?? max) - 0.1))
  else if (edge === 'end') x.end = round3(clamp((end ?? max) + delta, start + 0.1, max))
  else {
    const len = end == null ? 0 : end - start
    x.start = round3(clamp(start + delta, 0, max - Math.max(len, 0.1)))
    if (end != null) x.end = round3(x.start + len)
  }
}

function handle(key, i, edge, label) {
  const x = draft[key][i]
  const value = edge === 'start' ? secs(x.start) : (secs(x.end) ?? reach())
  return h('span', {
    class: 'handle ' + edge, role: 'slider', tabindex: '0', 'data-key': `${key}-${i}-${edge}`, 'data-edge': edge,
    'aria-label': `${label}, ${edge}`, 'aria-valuemin': '0', 'aria-valuemax': String(Math.round(reach())),
    'aria-valuenow': String(round3(value)), 'aria-valuetext': clock(value),
    onkeydown: (e) => {
      const step = e.shiftKey ? FRAME : 1
      const delta = { ArrowLeft: -step, ArrowRight: step, PageDown: -10, PageUp: 10 }[e.key]
      if (delta == null) return
      e.preventDefault()
      pick = { list: key, index: i }
      move(key, i, edge, delta)
      render(`${key}-${i}-${edge}`)
    },
  })
}

function drag(e, key, i) {
  if (e.button > 0) return
  e.preventDefault()
  e.stopPropagation()
  const lane = e.target.closest('.lane'), width = lane.getBoundingClientRect().width
  const edge = e.target.dataset.edge || 'both', x0 = e.clientX, from = copy(draft[key][i])
  let moved = false
  const onMove = (m) => {
    if (!moved && Math.abs(m.clientX - x0) < 3) return
    moved = true
    move(key, i, edge, Math.round(((m.clientX - x0) / width) * reach() * 10) / 10, from)
    const el = lane.querySelector(`[data-range="${i}"]`)
    if (el) place(el, key, draft[key][i])
  }
  const onUp = () => {
    removeEventListener('pointermove', onMove)
    removeEventListener('pointerup', onUp)
    removeEventListener('pointercancel', onUp)
    pick = { list: key, index: i }
    render()
  }
  addEventListener('pointermove', onMove)
  addEventListener('pointerup', onUp)
  addEventListener('pointercancel', onUp)
}

function place(el, key, x) {
  const start = secs(x.start) ?? 0
  const end = key === 'scenes' ? start + reach() * 0.008 : (secs(x.end) ?? reach())
  el.style.left = percent(start)
  el.style.width = `${clamp(((end - start) / reach()) * 100, 0, 100)}%`
}

function drawPlayhead() {
  const p = document.querySelector('.playhead')
  if (p) p.style.left = percent(now())
}

function drawTimeline() {
  const box = $('timeline')
  box.hidden = !TIMED.includes(tab)
  if (box.hidden) return
  if (box.contains(document.activeElement) && document.activeElement.matches('select')) return
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.key : null
  const scrolled = box.querySelector('.scroll')?.scrollLeft || 0
  const track = h('div', { class: 'track' })
  track.style.width = `${zoom * 100}%`
  const total = reach()
  const step = [1, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600].find((s) => s >= total / (8 * zoom)) || 3600
  const ruler = h('div', { class: 'ruler', 'aria-hidden': 'true' })
  for (let t = 0; t <= total; t += step) {
    const mark = h('span', {}, clock(t))
    mark.style.left = percent(t)
    ruler.append(mark)
  }
  track.append(ruler)
  for (const [key, title] of [['segments', 'Skips'], ['scenes', 'Scenes'], ['filters', 'Content']]) {
    if (!list(key).length && !(key === 'segments' && tab === 'skips')) continue
    const lane = h('div', {
      class: 'lane', role: 'group', 'aria-label': title,
      onpointerdown: (e) => {
        if (e.target !== lane) return
        const r = lane.getBoundingClientRect()
        seek(clamp((e.clientX - r.left) / r.width, 0, 1) * total)
      },
    })
    // Ranges that overlap get rows of their own, so each stays visible and can be taken hold of.
    const rows = []
    const rowOf = list(key).map((x) => {
      const start = secs(x.start) ?? 0, end = key === 'scenes' ? start + total * 0.008 : (secs(x.end) ?? total)
      let row = rows.findIndex((free) => free <= start)
      if (row < 0) row = rows.length
      rows[row] = end
      return row
    })
    lane.style.height = `${Math.max(1, rows.length) * 2.1}rem`
    list(key).forEach((x, i) => {
      const label = rangeName(key, i)
      const picked = pick?.list === key && pick.index === i
      const el = h('div', {
        class: `range ${key === 'segments' ? 't-' + x.type : key === 'scenes' ? 't-scene' : 't-filter'}${picked ? ' picked' : ''}`,
        'data-range': String(i), onpointerdown: (e) => drag(e, key, i),
      },
      h('span', {
        role: 'button', tabindex: '0', 'data-key': `${key}-${i}`, 'aria-pressed': String(picked),
        'aria-label': `${label}, from ${clock(secs(x.start) ?? 0)}${key === 'scenes' ? '' : ' to ' + (x.end == null ? 'the end' : clock(secs(x.end)))}`,
        onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); pick = { list: key, index: i }; tab = { segments: 'skips', scenes: 'scenes', filters: 'filters' }[key]; render(`${key}-${i}`) } },
      }, label),
      key !== 'scenes' && handle(key, i, 'start', label), key !== 'scenes' && handle(key, i, 'end', label))
      place(el, key, x)
      el.style.top = `${rowOf[i] * 2.1 + 0.15}rem`
      lane.append(el)
    })
    track.append(h('div', { class: 'lane-name' }, title), lane)
  }
  if (player) track.append(h('div', { class: 'playhead' }))
  const scroll = h('div', { class: 'scroll' }, track)
  box.replaceChildren(h('div', { class: 'row' }, h('label', {}, 'Zoom ', select('Zoom', [['1', 'Whole length'], ['4', '4 times'], ['16', '16 times']], String(zoom), (v) => { zoom = Number(v); $('timeline').querySelector('select').blur(); drawTimeline() }))), scroll)
  scroll.scrollLeft = scrolled
  drawPlayhead()
  if (focused) box.querySelector(`[data-key="${focused}"]`)?.focus()
}

// ---------------------------------------------------------------- marking at the time playing

const picked = (key) => (pick?.list === key ? draft[key]?.[pick.index] : null)

function newSegment(type, at) {
  const len = { intro: 60, recap: 45, credits: 90, preview: 30, postcredits: 60, commercial: 120, custom: 30 }[type]
  const max = duration() || at + len
  const start = round3(clamp(at, 0, Math.max(0, max - 1)))
  const s = { id: newId('seg'), type, start, end: round3(Math.min(max, start + len)) }
  if (type === 'credits' && duration() && max - start <= len) delete s.end
  return s
}

function mark(edge) {
  const at = round3(now())
  const seg = picked('segments') || picked('filters'), scene = picked('scenes')
  if (seg) {
    const start = secs(seg.start), end = secs(seg.end)
    if (edge === 'start') {
      if (end != null && at >= end) { seg.start = end; seg.end = round3(Math.max(at, end + 0.1)) } else seg.start = at
    } else if (at <= start) { seg.start = at; seg.end = start } else seg.end = at
    changedAll()
  } else if (scene && edge === 'start') {
    scene.start = at
    changedAll()
  } else {
    const s = newSegment(addType, at)
    if (edge === 'end') Object.assign(s, { start: round3(Math.max(0, at - 30)), end: at })
    add('segments', s)
  }
}

function nudge(delta) {
  if (pick && draft[pick.list]?.[pick.index]) { move(pick.list, pick.index, 'both', delta); changedAll() } else seek(now() + delta)
}

function lineStartsNow() {
  const lyrics = sub(sub(draft, 'audio'), 'lyrics')
  const lines = (lyrics.lines ||= [])
  const at = Math.round(now() * 100) / 100
  const i = Math.min(cursor, lines.length)
  const start = Math.max(at, i > 0 ? secs(lines[i - 1].start) : 0)
  if (i < lines.length) lines[i].start = start
  else lines.push({ start, text: '' })
  cursor = i + 1
  changedAll()
}

function drawMarkbar() {
  const bar = $('markbar')
  bar.hidden = !player || !(TIMED.includes(tab) || tab === 'lyrics')
  if (bar.hidden) return
  const step = (d) => () => { player.pause(); seek(now() + d) }
  bar.replaceChildren(
    h('span', { class: 'clock', id: 'clock' }, clock(now())),
    button(player.paused ? 'Play' : 'Pause', () => { if (player.paused) play(); else player.pause(); setTimeout(drawMarkbar, 50) }, { 'data-key': 'play' }),
    button('−1 s', () => nudge(-1), { 'data-key': 'back1', title: 'What is picked, a second earlier; with nothing picked, back a second' }),
    button('‹ Frame', step(-FRAME), { 'data-key': 'backf' }),
    button('Frame ›', step(FRAME), { 'data-key': 'onf' }),
    button('+1 s', () => nudge(1), { 'data-key': 'on1', title: 'What is picked, a second later; with nothing picked, on a second' }),
    ...(tab === 'lyrics'
      ? [button('Line starts now', lineStartsNow, { class: 'primary', 'data-key': 'line' })]
      : [
          button('Mark start', () => mark('start'), { class: 'primary', 'data-key': 'ms' }),
          button('Mark end', () => mark('end'), { class: 'primary', 'data-key': 'me' }),
          pick ? button('New part', () => { pick = null; render() }) : select('Kind of part to mark', SEG_TYPES, addType, (v) => { addType = v }),
          pick && button('Preview from just before', () => { const x = draft[pick.list]?.[pick.index]; if (x) { seek(secs(x.start) - 5); play() } }),
        ].filter(Boolean)),
  )
}

// ---------------------------------------------------------------- tabs

const audioFile = () => state.format === 'wittyaudio'
const single = () => state.scope === 'item' || state.scope === 'song'
const count = (name, n) => (n ? `${name} (${n})` : name)

function tabs() {
  const audio = audioFile(), scope = state.scope
  return [
    scope === 'song' && ['lyrics', 'Lyrics'],
    audio && ['music', 'Music'],
    ['skips', count('Skips', list('segments').length)],
    single() && ['scenes', count(audio ? 'Chapters' : 'Scenes', list('scenes').length)],
    scope === 'item' && ['filters', count('Content', list('filters').length)],
    ['details', 'Details'],
    ['pictures', 'Pictures'],
    scope === 'item' && ['subtitles', count('Subtitles', list('subtitles').length)],
    ['languages', count('Languages', Object.keys(draft.translations || {}).length)],
    ['file', 'File'],
  ].filter(Boolean)
}

function drawTabs() {
  const all = tabs()
  if (!all.some(([v]) => v === tab)) tab = all[0][0]
  const go = (v) => { tab = v; pick = null; render('tab-' + v) }
  $('tabs').replaceChildren(...all.map(([v, label], i) => h('button', {
    type: 'button', role: 'tab', id: 'tab-' + v, 'data-key': 'tab-' + v, 'aria-controls': 'panel', 'aria-selected': String(v === tab),
    tabindex: v === tab ? '0' : '-1', onclick: () => go(v),
    onkeydown: (e) => {
      const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: all.length - 1 }[e.key]
      if (to == null) return
      e.preventDefault()
      go(all[(to + all.length) % all.length][0])
    },
  }, label)))
  $('panel').setAttribute('aria-labelledby', 'tab-' + tab)
}

const itemRow = (key, i, ...children) => h('li', {
  class: 'item' + (pick?.list === key && pick.index === i ? ' picked' : ''), 'data-item': `${key}-${i}`,
  onfocusin: (e) => {
    if (pick?.list === key && pick.index === i) return
    pick = { list: key, index: i }
    for (const el of document.querySelectorAll('.item.picked')) el.classList.remove('picked')
    e.currentTarget.classList.add('picked')
    drawTimeline()
    drawMarkbar()
  },
}, ...children)
const helpText = (t) => h('p', { class: 'muted' }, t)

const panels = {
  skips() {
    const rows = list('segments').map((s, i) => {
      const n = `Part ${i + 1}`
      return itemRow('segments', i,
        select(`${n}: kind`, SEG_TYPES, s.type, (v) => { s.type = v; changedAll() }),
        time(`${n}: start`, s, 'start'), time(`${n}: end`, s, 'end', true, 'the end'),
        select(`${n}: what the player does`, ACTIONS, s.action || (s.type === 'postcredits' ? 'mark' : 'button'), (v) => { s.action = v; changed() }),
        text(`${n}: name`, s, 'label', 200, { class: 'wide', placeholder: s.type === 'custom' ? 'Name it' : 'Name (optional)' }),
        text(`${n}: note`, s, 'note', 2000, { class: 'wide', placeholder: 'Note (optional)' }),
        player && button('Preview', () => { pick = { list: 'segments', index: i }; seek(secs(s.start) - 5); play() }, { 'aria-label': `Preview part ${i + 1}` }),
        button('Remove', () => removeAt('segments', i), { class: 'danger', 'aria-label': `Remove part ${i + 1}` }))
    })
    const absent = draft.absent || []
    return [
      helpText(single() ? 'Parts to skip or know about. What is here wins over the file’s chapters and anything found by itself.' : `Defaults for everything in this ${state.scope}. A file of its own beside one of them wins.`),
      rows.length ? h('ul', { class: 'list', 'aria-label': 'Parts' }, rows) : helpText('No parts yet.'),
      h('div', { class: 'add' }, select('Kind of part to add', SEG_TYPES, addType, (v) => { addType = v }),
        button(player ? 'Add here' : 'Add', () => add('segments', newSegment(addType, now())), { 'data-key': 'addseg' })),
      h('fieldset', {}, h('legend', {}, 'This has none of these:'),
        helpText('Ticked kinds aren’t taken from anywhere else: for an episode with no intro, say.'),
        SEG_TYPES.filter((x) => x[0] !== 'postcredits').map(([v, l]) => check(l, absent.includes(v), (on) => {
          put(draft, 'absent', on ? [...(draft.absent || []), v] : (draft.absent || []).filter((y) => y !== v))
          changed()
        }))),
    ]
  },
  scenes() {
    const audio = audioFile(), chapters = state.chapters || []
    const rows = list('scenes').map((s, i) => {
      const n = `Scene ${i + 1}`
      return itemRow('scenes', i,
        h('span', { class: 'muted', 'aria-hidden': 'true' }, String(i + 1)),
        text(`${n}: title`, s, 'title', 200, { class: 'wide', placeholder: 'Title' }),
        time(`${n}: start`, s, 'start'),
        !audio && time(`${n}: picture from`, s, 'thumbnailAt', true, 'its start'),
        text(`${n}: description`, s, 'description', 2000, { class: 'wide', placeholder: 'Description (optional)' }),
        player && !audio && button('Picture here', () => { s.thumbnailAt = Math.round(now() * 10) / 10; changedAll() }),
        button('Remove', () => removeAt('scenes', i), { class: 'danger', 'aria-label': `Remove scene ${i + 1}` }))
    })
    return [
      helpText((audio ? 'Chapters of an audiobook or a long recording.' : 'Scenes take the place of the video’s own chapters in the player.') + (chapters.length ? ' It has chapters of its own: copy them in to start from those.' : '')),
      h('ul', { class: 'list', 'aria-label': audio ? 'Chapters' : 'Scenes' }, rows),
      h('div', { class: 'add' },
        button(player ? 'Add one here' : 'Add one', () => add('scenes', { id: newId('scene'), title: `Scene ${list('scenes').length + 1}`, start: Math.round(now() * 10) / 10 }), { 'data-key': 'addscene' }),
        chapters.length && button(`Copy its ${chapters.length} chapter${chapters.length === 1 ? '' : 's'}`, () => {
          draft.scenes = [...list('scenes'), ...chapters.map((c, k) => ({ id: newId('scene'), title: c.title || `Chapter ${k + 1}`, start: c.start }))]
          changedAll()
        })),
    ]
  },
  filters() {
    const rows = list('filters').map((f, i) => {
      const n = `Filter ${i + 1}`
      return itemRow('filters', i,
        select(`${n}: what it is`, CATEGORIES, f.category, (v) => { f.category = v; changedAll() }),
        select(`${n}: how strong`, [['0', 'Not said'], ['1', 'Mild'], ['2', 'Moderate'], ['3', 'Strong']], String(f.severity || 0), (v) => { put(f, 'severity', Number(v) || null); changed() }),
        time(`${n}: start`, f, 'start'), time(`${n}: end`, f, 'end'),
        select(`${n}: suggestion`, [['', 'No suggestion'], ['skip', 'Suggest skipping'], ['mute', 'Suggest muting'], ['warn', 'Suggest a warning']], f.action, (v) => { put(f, 'action', v); changed() }),
        text(`${n}: what it is, briefly`, f, 'label', 200, { class: 'wide', placeholder: 'Label (optional)' }),
        button('Remove', () => removeAt('filters', i), { class: 'danger', 'aria-label': `Remove filter ${i + 1}` }))
    })
    return [
      helpText('Mark what some people may not want to see or hear. Each person chooses in their own settings whether to skip, mute or be warned.'),
      h('ul', { class: 'list', 'aria-label': 'Content filters' }, rows),
      h('div', { class: 'add' }, button(player ? 'Add one here' : 'Add one', () => {
        const s = Math.round(now() * 10) / 10
        add('filters', { id: newId('filter'), category: 'language', start: s, end: round3(s + 2) })
      }, { 'data-key': 'addfilter' })),
    ]
  },
  lyrics() {
    const lyrics = draft.audio?.lyrics || {}
    const set = () => sub(sub(draft, 'audio'), 'lyrics')
    const rows = (lyrics.lines || []).map((l, i) => h('li', {
      class: 'item' + (i === cursor ? ' picked' : ''), onfocusin: () => { cursor = i },
    },
    time(`Line ${i + 1}: starts`, l, 'start'),
    text(`Line ${i + 1}: words`, l, 'text', 1000, { class: 'wide' }),
    text(`Line ${i + 1}: who sings it`, l, 'singer', 200, { placeholder: 'Singer' }),
    player && button('Play', () => { seek(secs(l.start) - 2); play() }, { 'aria-label': `Play line ${i + 1}` }),
    button('Remove', () => { set().lines.splice(i, 1); changedAll() }, { class: 'danger', 'aria-label': `Remove line ${i + 1}` })))
    const paste = h('textarea', { rows: 4 })
    return [
      helpText('The words, line by line in time. Play the song and press “Line starts now” as each line begins, or type the times.'),
      languageField('Language of the words', lyrics.language || '', (v) => { put(set(), 'language', v); changedAll() }),
      check('Instrumental: no words', lyrics.instrumental, (on) => { put(set(), 'instrumental', on || null); changed() }),
      h('ol', { class: 'list', 'aria-label': 'Lines' }, rows),
      h('div', { class: 'add' }, button('Add a line', () => {
        const lines = (set().lines ||= [])
        lines.push({ start: lines.length ? round3(secs(lines[lines.length - 1].start) + 3) : 0, text: '' })
        changedAll()
      }, { 'data-key': 'addline' })),
      field('Paste words to time them', paste, 'One line each. They replace the lines above, with no times yet.'),
      button('Use these words', () => {
        const lines = paste.value.split('\n').map((x) => x.trim()).filter(Boolean).map((x) => ({ start: 0, text: x }))
        if (!lines.length) return
        set().lines = lines
        cursor = 0
        changedAll()
      }),
      field('The words without times', h('textarea', {
        rows: 4, value: lyrics.plain || '', oninput: (e) => { put(set(), 'plain', e.target.value); changed() },
      })),
    ]
  },
  music() {
    const a = sub(draft, 'audio'), scope = state.scope, song = scope === 'song'
    const gain = (label, key, hint) => {
      const g = a.loudness || {}
      const input = number(label, g, key)
      input.addEventListener('input', () => { a.loudness = g })
      return field(label, input, hint)
    }
    return [
      helpText(scope === 'album' ? 'Details for every song of this album. A song’s own file wins over these.' : 'What is filled in here replaces what the song’s tags say. The song file itself is never changed.'),
      field('Artists', words('Artists', a, 'artists'), 'Separated by commas.'),
      field('Album', text('Album', a, 'album', 200)),
      field('Album artist', text('Album artist', a, 'albumArtist', 200)),
      song && field('Track', number('Track', a, 'track')),
      song && field('Tracks in all', number('Tracks in all', a, 'trackTotal')),
      song && field('Disc', number('Disc', a, 'disc')),
      song && field('Discs in all', number('Discs in all', a, 'discTotal')),
      field('Composers', words('Composers', a, 'composers'), 'Separated by commas.'),
      field('Lyricists', words('Lyricists', a, 'lyricists'), 'Separated by commas.'),
      field('Moods', words('Moods', a, 'moods'), 'Separated by commas.'),
      field('Label', text('Label', a, 'label', 200)),
      song && field('ISRC', text('ISRC', a, 'isrc', 20), 'Such as GB-AAA-26-00001.'),
      field('Barcode', text('Barcode', a, 'barcode', 200)),
      song && field('Beats a minute', number('Beats a minute', a, 'bpm')),
      song && field('Key', text('Key', a, 'key', 16), 'Such as A minor or F#m.'),
      song && check('Explicit', a.explicit, (on) => { put(a, 'explicit', on || null); changed() }),
      check('Compilation', a.compilation, (on) => { put(a, 'compilation', on || null); changed() }),
      scope === 'artist' && field('Biography', text('Biography', a, 'biography', 20000, { rows: 5 })),
      h('h2', {}, 'Loudness and trimming'),
      gain('Track gain (dB)', 'trackGain', 'How much to change it so every song plays as loud.'),
      gain('Album gain (dB)', 'albumGain'),
      gain('Track peak', 'trackPeak'),
      gain('Album peak', 'albumPeak'),
      song && field('Start playing at', time('Start playing at', a, 'trimStart', true, 'the start')),
      song && field('Stop playing at', time('Stop playing at', a, 'trimEnd', true, 'the end'), 'Before a long silence or a hidden track.'),
      song && field('Fade in (seconds)', time('Fade in', a, 'fadeIn', true, 'none')),
      song && field('Fade out (seconds)', time('Fade out', a, 'fadeOut', true, 'none')),
    ]
  },
  details() {
    const m = sub(draft, 'metadata'), audio = audioFile(), scope = state.scope
    const out = [
      helpText('What is filled in here replaces what was found. Leave a box empty to keep what was found.'),
      field(scope === 'album' ? 'Album title' : 'Title', text('Title', m, 'title', 200)),
      field('Original title', text('Original title', m, 'originalTitle', 200)),
      field('Sort as', text('Sort as', m, 'sortTitle', 200)),
      !audio && field('Edition', text('Edition', m, 'edition', 200), 'Director’s Cut, Extended…'),
      field('Year', number('Year', m, 'year')),
      field('Release date', text('Release date', m, 'releaseDate', 10, { placeholder: '2023-05-19' })),
      !audio && field('Tagline', text('Tagline', m, 'tagline', 200)),
      field('Overview', text('Overview', m, 'overview', 20000, { rows: 5 })),
      field('Genres', words('Genres', m, 'genres'), 'Separated by commas.'),
      field('Tags', words('Tags', m, 'tags'), 'Separated by commas.'),
      !audio && field('Content rating', text('Content rating', m, 'contentRating', 200)),
      field('Studios', words('Studios', m, 'studios'), 'Separated by commas.'),
      field('Countries', words('Countries', m, 'countries'), 'Separated by commas.'),
      field('Languages spoken', words('Languages spoken', m, 'languages'), 'Codes such as en or ja, separated by commas.'),
      field('Collection', text('Collection', m, 'collection', 200)),
    ]
    if (scope === 'item') {
      const p = sub(draft, 'playback')
      const choose = (label, options, key, hint) => field(label, select(label, options, p[key], (v) => { put(p, key, v); changed() }), hint)
      out.push(
        field('Kind of episode', select('Kind of episode', [['', 'Not said'], ['canon', 'Part of the story'], ['filler', 'Filler'], ['mixed', 'Partly filler'], ['recap', 'Recap episode']], m.episodeKind, (v) => { put(m, 'episodeKind', v); changed() }), 'Mostly for anime: whether it is part of the story.'),
        h('h2', {}, 'Playing'),
        field('Start playing at', time('Start playing at', p, 'startAt', true, 'the start'), 'The first time: past a studio logo, say.'),
        languageField('Sound in', p.audioLanguage || '', (v) => { put(p, 'audioLanguage', v); changedAll() }),
        languageField('Subtitles in', p.subtitleLanguage || '', (v) => { put(p, 'subtitleLanguage', v); changedAll() }),
        choose('Subtitles', [['', 'As each person chooses'], ['off', 'Off'], ['forced', 'Only forced subtitles'], ['always', 'Always']], 'subtitleMode'),
        field('Louder or quieter (dB)', number('Louder or quieter', p, 'volumeDb'), 'For a file much quieter or louder than the rest: −30 to 30.'),
        choose('Picture shape', [['', 'As the file says'], ...['4:3', '16:9', '1.85:1', '2:1', '2.35:1', '2.39:1', '21:9', ...(p.aspectRatio ? [p.aspectRatio] : [])].filter((v, i, a) => a.indexOf(v) === i).map((v) => [v, v])], 'aspectRatio', 'For a file that says the wrong shape.'),
      )
    }
    out.push(h('h2', {}, 'Notes'), field('Notes', text('Notes', draft, 'notes', 20000, { rows: 4 }), 'Anything worth saying about this file.'))
    return out
  },
  pictures() {
    const roles = audioFile()
      ? [['poster', 'Cover'], ['back', 'Back of the sleeve'], ['artist', 'Artist'], ['disc', 'Disc'], ['square', 'Square'], ['backdrop', 'Backdrop']]
      : [['poster', 'Poster'], ['backdrop', 'Backdrop'], ['logo', 'Logo'], ['thumb', 'Episode picture'], ['banner', 'Banner'], ['clearart', 'Clear art'], ['disc', 'Disc'], ['square', 'Square']]
    const src = (name) => `api/files/${name.split('/').map(encodeURIComponent).join('/')}?v=${pictureRound}`
    const types = 'image/jpeg,image/png,image/webp'
    const boxes = roles.map(([role, label]) => {
      const have = [].concat(draft.artwork?.[role] || [])
      const send = (query) => (file) => run(() => call('PUT', `api/images/${role}${query}`, file), `${label} saved.`)
      return h('section', { class: 'picture', 'aria-label': label },
        h('h2', {}, have.length > 1 ? `${label} · ${have.length} pictures` : label),
        have[0] ? h('img', { src: src(have[0]), alt: label }) : h('p', { class: 'muted' }, 'None'),
        have.length > 1 && h('ul', { class: 'list others', 'aria-label': `Other pictures for ${label}` }, have.slice(1).map((name, i) => h('li', { class: 'item' },
          h('img', { src: src(name), alt: `${label} ${i + 2}` }),
          button('Show first', () => run(() => call('PUT', `api/images/${role}?first=${encodeURIComponent(name)}`), `${label} saved.`), { 'aria-label': `Show ${label} ${i + 2} first` }),
          button('Remove', () => run(() => call('DELETE', `api/images/${role}?name=${encodeURIComponent(name)}`), `${label} taken out.`), { class: 'danger', 'aria-label': `Remove ${label} ${i + 2}` })))),
        h('div', { class: 'row' },
          fileButton(have[0] ? 'Replace' : 'Add', types, send('')),
          have[0] && have.length < 32 && fileButton('Add another', types, send('?add=1')),
          have[0] && button('Remove', () => run(() => call('DELETE', `api/images/${role}?name=${encodeURIComponent(have[0])}`), `${label} taken out.`), { class: 'danger', 'aria-label': `Remove ${label}` })))
    })
    return [helpText('Pictures kept in the file itself, so they go wherever it goes. JPEG, PNG or WebP, 16 MB at most.'), h('div', { class: 'pictures' }, boxes)]
  },
  subtitles() {
    let lang = '', forced = false, sdh = false
    const rows = list('subtitles').map((s) => h('li', { class: 'item' },
      h('strong', {}, s.title || (s.language ? langName(s.language) : s.file.replace(/^subtitles\//, ''))),
      h('span', { class: 'muted' }, [s.file, s.forced && 'forced', s.sdh && 'for the deaf and hard of hearing'].filter(Boolean).join(' · ')),
      button('Remove', () => run(() => call('DELETE', `api/subtitles/${encodeURIComponent(s.file.replace(/^subtitles\//, ''))}`), 'Taken out.'), { class: 'danger', 'aria-label': `Remove ${s.file}` })))
    const box = h('div', { class: 'add' })
    box.append(
      language('Language of the subtitles', '', (v) => { lang = v }),
      check('Forced', false, (on) => { forced = on }),
      check('For the deaf and hard of hearing', false, (on) => { sdh = on }),
      fileButton('Add a subtitle file…', '.srt,.vtt,.ass,.ssa', (f) => {
        const ext = (/\.(srt|vtt|ass|ssa)$/i.exec(f.name)?.[1] || 'srt').toLowerCase()
        const tag = isTag(lang) ? lang : 'und'
        let n = 1
        let name
        do { name = [tag, forced && 'forced', sdh && 'sdh', String(n)].filter(Boolean).join('.') + '.' + ext; n += 1 } while (list('subtitles').some((s) => s.file === 'subtitles/' + name))
        const q = new URLSearchParams()
        if (lang) q.set('language', lang)
        if (forced) q.set('forced', '1')
        if (sdh) q.set('sdh', '1')
        run(() => call('PUT', `api/subtitles/${name}?${q}`, f), 'Subtitles added.')
      }))
    return [helpText('Subtitle files kept in the file itself (SRT, WebVTT, ASS or SSA, UTF-8, 2 MB at most).'), h('ul', { class: 'list', 'aria-label': 'Subtitle files' }, rows), box]
  },
  languages() {
    const all = draft.translations || {}
    const tags = Object.keys(all)
    if (!tags.includes(translating)) translating = tags[0] || ''
    const out = [
      helpText('The file’s own text is in one language; add others and translate each name, title and the details.'),
      languageField('This file is written in', draft.language || '', (v) => { put(draft, 'language', v); changedAll() }),
      languageField('Add a language', '', (v) => {
        if (!v || sub(draft, 'translations')[v]) return
        ensureIds()
        draft.translations[v] = {}
        translating = v
        changedAll()
      }),
    ]
    if (!translating) return out
    const tr = all[translating]
    out.push(h('div', { class: 'row' },
      h('label', {}, 'Translation ', select('Translation to edit', tags.map((t) => [t, langName(t)]), translating, (v) => { translating = v; render() })),
      button('Remove this language', () => {
        if (!confirm(`Remove the ${langName(translating)} translation?`)) return
        delete draft.translations[translating]
        changedAll()
      }, { class: 'danger' })))
    const line = (label, holder, key, max, placeholder, rows) => {
      // The holder is only put in the translation once something is typed.
      const value = holder.get()[key] ?? ''
      return field(label, h(rows ? 'textarea' : 'input', {
        maxlength: max, rows, placeholder: placeholder || '', lang: translating, value,
        oninput: (e) => { put(holder.make(), key, e.target.value); changed() },
      }))
    }
    const part = (kind, id) => ({ get: () => tr[kind]?.[id] || {}, make: () => sub(sub(tr, kind), id) })
    const meta = { get: () => tr.metadata || {}, make: () => sub(tr, 'metadata') }
    const root = { get: () => tr, make: () => tr }
    ensureIds()
    const named = list('segments').filter((s) => s.label || s.type === 'custom')
    if (named.length) out.push(h('h2', {}, 'Names of parts'), ...named.map((s) => line(s.label || `Other part at ${clock(secs(s.start))}`, part('segments', s.id), 'label', 200, s.label)))
    if (list('scenes').length) out.push(h('h2', {}, audioFile() ? 'Chapters' : 'Scenes'), ...list('scenes').map((s) => line(s.title, part('scenes', s.id), 'title', 200, s.title)))
    const labelled = list('filters').filter((f) => f.label)
    if (labelled.length) out.push(h('h2', {}, 'Content filters'), ...labelled.map((f) => line(f.label, part('filters', f.id), 'label', 200, f.label)))
    const m = draft.metadata || {}
    out.push(h('h2', {}, 'Details'),
      line('Title', meta, 'title', 200, m.title),
      !audioFile() && line('Tagline', meta, 'tagline', 200, m.tagline),
      line('Overview', meta, 'overview', 20000, m.overview, 4),
      line('Notes', root, 'notes', 20000, draft.notes, 3))
    const lines = draft.audio?.lyrics?.lines || []
    if (state.scope === 'song' && lines.length) {
      out.push(h('h2', {}, 'Lyrics'), helpText('Each line keeps the song’s own time.'), ...lines.map((l, i) => field(`${clock(secs(l.start))}  ${l.text}`, h('input', {
        maxlength: 1000, lang: translating, value: tr.lyrics?.lines?.find((x) => secs(x.start) === secs(l.start))?.text || '',
        oninput: (e) => {
          const before = tr.lyrics?.lines || []
          tr.lyrics = { ...(tr.lyrics || {}), lines: lines.map((x, k) => ({ start: x.start, text: k === i ? e.target.value : before.find((y) => secs(y.start) === secs(x.start))?.text || '' })) }
          changed()
        },
      }))))
    }
    return out
  },
  file() {
    const info = state.info, id = info?.identity, a = info?.authorship
    const facts = [['Where', state.path]]
    if (id) {
      const fit = { exact: 'this very file', 'same-cut': 'the same cut', 'other-cut': 'another cut', unchecked: 'not checked' }[state.match?.result]
      facts.push(['Made for', `${id.fileName || 'a file'}, ${clock(secs(id.durationSec))} long${fit ? ' · ' + fit : ''}`])
    }
    if (a?.author) facts.push(['By', a.author])
    if (a?.tool) facts.push(['Written with', `${a.tool.name} ${a.tool.version || ''}`])
    facts.push(['Format', `.${state.format}, version ${info?.version || state.version}`])
    return [
      state.newer && h('p', { class: 'warn' }, `This file follows a newer version of the format than this program knows (${state.version}). What it doesn’t know is kept when it is saved.`),
      h('dl', {}, facts.map(([k, v]) => [h('dt', {}, k), h('dd', {}, v)])),
      h('div', { class: 'add' },
        info && h('a', { class: 'button', href: 'api/export', download: '' }, 'Export'),
        fileButton('Import…', '.wittyinfo,.wittyaudio,.json', async (f) => {
          if (dirty() && !confirm('Importing replaces what you have changed and not saved. Go on?')) return
          draft = null
          if (!await run(() => call('POST', 'api/import', f), 'Imported.')) { draft = copy(saved); render() }
        }),
        state.fileFound && button('Remove this file', async () => {
          if (!confirm('Remove the file? A copy is kept with .bak on the end.')) return
          draft = null
          if (!await run(() => call('DELETE', 'api/info'), 'Removed. A copy was kept with .bak on the end.')) { draft = copy(saved); render() }
        }, { class: 'danger' })),
    ]
  },
}

// ---------------------------------------------------------------- drawing

function drawStatus() {
  const parts = [h('span', { class: 'badge' }, state.fileFound ? 'Beside the file' : 'Not saved yet')]
  if (dirty()) parts.push(h('span', { class: 'badge' }, 'Changed'))
  const a = state.info?.authorship
  if (a?.author) parts.push(h('span', { class: 'muted' }, `By ${a.author}${a.updated ? ', ' + new Date(a.updated).toLocaleString() : ''}`))
  const status = $('status')
  const words = parts.map((p) => p.textContent).join('|')
  if (status.dataset.words !== words) { status.dataset.words = words; status.replaceChildren(...parts) }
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
  if (state.probeSaid) notices.push(h('p', { class: 'warn' }, `The length isn’t known from here: ${state.probeSaid}`))
  $('notices').replaceChildren(...notices)
}

// render draws everything again, and puts the focus back where it was (or on focusKey).
function render(focusKey) {
  if (!draft) return
  const active = document.activeElement
  const key = focusKey || active?.dataset?.key
  const label = active?.getAttribute?.('aria-label')
  const inPanel = $('panel').contains(active)
  drawHeader()
  drawTabs()
  drawStatus()
  const panel = $('panel')
  panel.replaceChildren(...[panels[tab]()].flat(Infinity).filter((x) => x instanceof Node))
  drawTimeline()
  drawMarkbar()
  drawSkip()
  if (key) document.querySelector(`[data-key="${CSS.escape(key)}"]`)?.focus()
  else if (inPanel && label) panel.querySelector(`[aria-label="${CSS.escape(label)}"]`)?.focus()
}

$('save').addEventListener('click', save)
$('undo').addEventListener('click', () => { draft = copy(saved); pick = null; showProblems(''); render() })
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
  if (audioFile()) addType = 'custom'
  makePlayer()
  render()
}).catch((e) => {
  $('intro').textContent = 'The file could not be read.'
  showProblems(`${e.message} Open the address the wittyinfo program printed, key and all.`)
})
