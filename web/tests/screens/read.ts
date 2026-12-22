// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Reads a drawn page off the screen, in the form of a golden case's expected.layout. Everything comes from the page
// itself: what is in it and in what order, the words on it, its computed styles and its boxes, what Chrome tells
// assistive technology, and what a press does. README.md says the few things that can't be read that way.
import { CARD_STYLES } from '../../src/sdui/cardStyles'
import type { Action, Document, Picture } from '../../src/sdui/screens'
import { renderToStaticMarkup } from 'react-dom/server'
import { sduiIcon } from '../../src/sdui/render/icons'
import type { ReactElement } from 'react'

type Read = Record<string, unknown>
type Accessible = HTMLElement & { computedRole: string; computedName: string }
type Acted = { take: () => Action | undefined; saved: () => boolean }

const ISOLATES = /[⁦-⁩]/g
const said = (s: string | null | undefined) => (s || '').replace(ISOLATES, '').replace(/\s+/g, ' ').trim()
const words = (el: Element) => said(el.textContent)
// As it reads on the screen, a paragraph apart from the next.
const lines1 = (el: Element) => said((el as HTMLElement).innerText ?? el.textContent)
const frame = () => new Promise((r) => requestAnimationFrame(() => r(undefined)))
const settle = async () => { await frame(); await frame() }
const points = (pixels: number, pt: number) => Math.round(pixels / pt)

// Chrome's roles in the words the golden cases use.
const ROLES: Record<string, string> = { link: 'button', generic: 'none', presentation: 'none', '': 'none', image: 'img', splitter: 'separator', paragraph: 'text', StaticText: 'text' }

// A row's control in words, as the golden layout has it: its kind, what it holds and how it stands ("switch on",
// "secret password set", "field Sam", "slider 40 %"). A secret says only whether one is set.
function controlWords(c: HTMLElement): string {
  const box = c.closest<HTMLElement>('.sdui-control')
  const kind = box?.dataset.kind || ''
  const v = c as HTMLInputElement
  const on = (c.getAttribute('aria-checked') ?? String(!!v.checked)) === 'true'
  const held = kind === 'switch' || kind === 'check' || kind === 'radio' ? (on ? 'on' : 'off')
    : kind === 'secret' ? (box!.dataset.set !== undefined || v.value ? 'set' : 'empty')
      : v.value ?? ''
  const off = v.disabled || c.getAttribute('aria-disabled') === 'true'
  return [kind, box?.dataset.input || '', held, box?.dataset.unit || '', v.required ? 'required' : '', off ? 'disabled' : ''].filter(Boolean).join(' ')
}

// Where a component's role and name are, when it isn't the component's own element.
const LISTS = new Set(['Shelf', 'Carousel', 'Grid', 'List', 'NumberedRow', 'TrackList'])
const COLLECTIONS = new Set(['Shelf', 'Carousel', 'Grid'])
const HELD = new Set([...LISTS, 'Hero', 'Tabs', 'CrossBar', 'WidgetGrid', 'Widget', 'Dock', 'SeasonList', 'Credits', 'Form', 'TimeGrid', 'TimeRow'])

export async function readPage(doc: Document, acted: Acted): Promise<Read> {
  const page = document.querySelector<HTMLElement>('[data-type="Page"]')!
  const main = page.closest<Accessible>('main')!
  const css = getComputedStyle(page)
  const pt = Number(css.getPropertyValue('--sdui-pt')) || 1
  const cls = (start: string) => Array.from(page.classList).find((c) => c.startsWith(start))?.slice(start.length) || ''
  const formFactor = cls('ff-')
  const rem = parseFloat(getComputedStyle(document.documentElement).fontSize)
  // Sizes in rem follow the browser's text size, which a television's page (in its own points) doesn't.
  const size = (el: Element) => Math.round(parseFloat(getComputedStyle(el).fontSize) / (formFactor === 'tv' ? pt : rem / 16))
  const role = (name: string) => { // the size a text of that role would have, where none is drawn
    const probe = page.appendChild(document.createElement('span'))
    probe.style.fontSize = `var(--sdui-text-${name})`
    const s = size(probe)
    probe.remove()
    return s
  }

  const pictures = new Map<string, Picture>()
  const collect = (v: unknown) => {
    if (!v || typeof v !== 'object') return
    const o = v as Record<string, unknown>
    if (typeof o.url === 'string' && typeof o.kind === 'string') pictures.set(o.url, o as unknown as Picture)
    Object.values(o).forEach(collect)
  }
  collect(doc.root)
  const pictureAt = (address: string) => {
    const p = pictures.get(address)
    return p ? `${p.kind} ${p.width ?? 0}` : ''
  }
  const imageIn = (el: Element): string => {
    if (el instanceof HTMLImageElement) return pictureAt(el.getAttribute('src') || '')
    const bg = /url\("([^"]+)"\)/.exec((el as HTMLElement).style?.backgroundImage || '')?.[1]
    return bg ? pictureAt(bg) : ''
  }
  const iconNames = new Map<string, string[]>()
  const iconOf = (svg: Element, wanted: string[]) => wanted.find((name) => {
    let drawn = iconNames.get(name)
    if (!drawn) {
      const box = document.createElement('div')
      box.innerHTML = renderToStaticMarkup(sduiIcon(name) as ReactElement)
      drawn = [box.innerHTML]
      iconNames.set(name, drawn)
    }
    return drawn[0] === svg.outerHTML
  })
  const icons = new Set<string>()
  const collectIcons = (v: unknown) => { if (v && typeof v === 'object') { const o = v as Record<string, unknown>; if (typeof o.icon === 'string') icons.add(o.icon); Object.values(o).forEach(collectIcons) } }
  collectIcons(doc.root)

  const visible: Read[] = []
  const presses: (() => Promise<void>)[] = []
  const focus: { el: HTMLElement; id: string }[] = []

  // The components directly inside one: those whose nearest component it is.
  const inside = (el: Element) => Array.from(el.querySelectorAll<Accessible>('[data-node]')).filter((c) => c.parentElement!.closest('[data-node]') === el)
  // data-echo: what the focused card says, repeated beside its row for the eye.
  const own = (el: Element, what: string) => Array.from(el.querySelectorAll<Accessible>(what)).filter((c) => c.closest('[data-node]') === el && !c.closest('[data-echo]'))
  // Its box as laid out, before any transform (a carousel's card is drawn smaller away from the middle).
  const width = (el: Element) => points((el as HTMLElement).offsetWidth ?? el.getBoundingClientRect().width, pt)
  const height = (el: Element) => points((el as HTMLElement).offsetHeight ?? el.getBoundingClientRect().height, pt)

  const linesOf = (el: Element): number => {
    for (let at: Element | null = el; at && !(at !== el && at.hasAttribute('data-node')); at = at.parentElement) {
      const s = getComputedStyle(at)
      const clamp = Number(s.getPropertyValue('-webkit-line-clamp'))
      if (clamp > 0) return clamp
      if (s.whiteSpace === 'nowrap' && s.textOverflow === 'ellipsis') return 1
      // Text that wraps inside a line that doesn't is not cut short.
      if (s.whiteSpace !== 'nowrap' && at.parentElement && getComputedStyle(at.parentElement).whiteSpace === 'nowrap') return 0
      if (at.hasAttribute('data-node')) break
    }
    return 0
  }

  const describe = (a: Action | undefined): string => {
    if (!a) return ''
    switch (a.type) {
      case 'navigate': case 'native': return `${a.type} ${a.to.replace(/[?&]q=word$/, '')}` // less the words the reader typed
      case 'play': return `play ${a.item}` + ((a.params as { resume?: boolean } | undefined)?.resume === false ? ' from the start' : '')
      case 'external': return `external ${a.url}`
      case 'command': return ['command', a.op, a.item, (a.params as { tab?: string } | undefined)?.tab].filter(Boolean).join(' ')
      default: return a.type
    }
  }
  // What pressing it does: a link by where it goes, anything else by pressing it.
  const press = async (el: HTMLElement | undefined, type: string): Promise<string> => {
    if (!el) return ''
    // The app's own screens have addresses here; which screen it is, the link says.
    if (el instanceof HTMLAnchorElement && el.dataset.native) return `native ${el.dataset.native}`
    if (el instanceof HTMLAnchorElement) return el.target === '_blank' ? `external ${el.getAttribute('href')}` : `navigate ${el.getAttribute('href')}`
    acted.take(); acted.saved()
    const lists = () => document.querySelectorAll('.as-list').length
    const had = lists()
    if (type === 'Form') {
      // A form is saved once something in it has changed.
      const form = el.closest('form')!
      const change = Array.from(form.querySelectorAll<HTMLElement>('[role=switch], input, select')).find((c) => !c.closest('[data-acts]'))
      // A switch or a tick box changes when pressed; a field (a password, a name) when something is typed into it.
      if (change instanceof HTMLInputElement && !['checkbox', 'radio', 'range', 'color'].includes(change.type)) {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(change, change.inputMode === 'numeric' ? '1234' : 'changed')
        change.dispatchEvent(new Event('input', { bubbles: true }))
      } else change?.click()
      await frame()
      acted.take()
      el.click()
    } else if (type === 'SearchBox') {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, 'word')
      el.dispatchEvent(new Event('input', { bubbles: true }))
      await frame()
      el.closest('form')?.requestSubmit()
    } else if (el instanceof HTMLSelectElement) {
      const was = el.value
      el.value = Array.from(el.options).find((o) => o.value !== was)?.value || was
      el.dispatchEvent(new Event('change', { bubbles: true }))
    } else if (el instanceof HTMLInputElement && el.type !== 'checkbox' && el.type !== 'radio') {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, el.type === 'range' || el.type === 'number' ? el.min || '1' : 'changed')
      el.dispatchEvent(new Event('input', { bubbles: true }))
      el.dispatchEvent(new Event('change', { bubbles: true }))
      el.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }))
      el.dispatchEvent(new FocusEvent('focusout', { bubbles: true }))
    } else el.click()
    await frame()
    const a = acted.take()
    if (a || type !== 'Button') return describe(a)
    // A Dock's control opens what it is for, here: choices to pick from, or the other way of laying the grid out.
    const opened = document.querySelector<HTMLElement>('[role=dialog]')
    if (opened) { opened.querySelector<HTMLElement>('button[aria-label="Close"], .modal-close')?.click(); await settle() }
    return opened || lists() !== had || acted.saved() ? 'command control.open' : ''
  }

  const read = async (was: Accessible, depth: number, parent: Accessible | null): Promise<void> => {
    // React may have drawn it again since its parent was read: read the one on the page.
    const el = was.isConnected ? was : document.querySelector<Accessible>(`[data-node="${CSS.escape(was.dataset.node!)}"]`) || was
    const type = el.dataset.type!
    const id = el.dataset.node!
    const e: Read = { id, type, depth }
    visible.push(e)

    // Its children: a strip's chosen tab holds what its panel does.
    const panelId = type === 'Tab' ? el.getAttribute('aria-controls') : null
    const panel = panelId && el.getAttribute('aria-selected') === 'true' ? document.getElementById(panelId) : null
    let children = panel ? Array.from(panel.querySelectorAll<Accessible>('[data-node]')).filter((c) => { const up = c.parentElement!.closest('[data-node]'); return !up || !panel.contains(up) }) : inside(el)
    if (type === 'Tabs' || type === 'CrossBar') children = children.filter((c) => c.dataset.type === 'Tab')

    // Role and name.
    const strip = type === 'Tabs' || type === 'CrossBar' ? own(el, '[role=tablist]')[0] : undefined
    const list = LISTS.has(type) ? own(el, '[role=list], ul, ol')[0] : undefined
    const control = type === 'ListItem' ? own(el, 'input, select, textarea, [role=switch], .sdui-control-row button')[0] : undefined
    const code = type === 'QR' ? own(el, '[role=img], svg, img, canvas')[0] : undefined
    const guide = type === 'TimeGrid' ? own(el, '[role=grid]')[0] : undefined
    const at = type === 'Page' ? main : guide || strip || list || control || code || own(el, '[data-press]')[0] || el
    const sayRole = at.computedRole
    e.role = LISTS.has(type) && !list ? 'list' : ROLES[sayRole] ?? sayRole
    if (sayRole === 'heading') e.role = `heading ${at.tagName.slice(1)}`
    if (type === 'Text' && e.role !== 'text' && sayRole !== 'heading') e.role = 'text'
    if (type === 'ListItem' && sayRole === 'generic') e.role = 'text'
    // A row with a control is that control to assistive technology: a switch, a text box, a choice, a slider.
    if (control) { e.role = ROLES[sayRole] ?? sayRole; e.control = controlWords(control) }
    // A grid the profile sees as a list is drawn as rows, not columns.
    const rows = type === 'Grid' && !!list && getComputedStyle(list).display !== 'grid'
    if (type === 'Grid' && !rows && e.role === 'list' && (formFactor === 'web' || formFactor === 'desktop' || page.dataset.focusEngine !== undefined)) e.role = 'grid'
    // A control is read with the words it is described by.
    // (Its subtitle and what it says at the end; a hint such as why it is off is said after the name, not in it.)
    const about = control ? (control.getAttribute('aria-describedby') || '').split(' ').filter(Boolean).map((x) => document.getElementById(x)!).filter((x) => x.dataset.part === 'subtitle' || x.dataset.part === 'trailing').map(words) : []
    // Chrome gives no computed name for a search field with words in it; its label is still what a screen reader says.
    const name = said(at.computedName) || (at.matches('input') ? said(at.getAttribute('aria-label')) : '')
    const named = [name, ...about].filter(Boolean).join(', ')
    const read1 = own(el, '[data-part=title], [data-part=text]').map(words).join('. ')
    e.label = type === 'Page' ? words(page.querySelector('h1') || page)
      : LISTS.has(type) && !list ? words(own(el, 'h2')[0] || document.createElement('i')) || (type === 'Grid' ? words(page.querySelector('h1')!) : '')
      : e.role === 'text' || e.role === 'alert' || e.role === 'status' ? named || read1 || lines1(el) : named
    if (type === 'Tab' && el.getAttribute('aria-selected') === 'true') e.label = `${named}, selected`
    if (e.role === 'none') e.label = ''

    // Words, by part.
    const text: Record<string, string> = {}, lines: Record<string, number> = {}
    const buttons: string[] = []
    let shows: string[] = []
    const part = (name: string) => own(el, `[data-part="${name}"]`)[0]
    for (const p of own(el, '[data-part]')) {
      const name = p.dataset.part!
      if (['progress', 'watched', 'seeAll', 'seeAllCard', 'more'].includes(name)) { if (name === 'progress' || name === 'watched') shows.push(name); continue }
      if (name in text) continue
      const value = name === 'facts' ? Array.from(p.children).map(words).join(' · ')
        : name === 'badges' ? Array.from(p.children).map(words).join(' ')
          : name === 'title' && p.querySelector('img') ? p.querySelector('img')!.alt : p.dataset.value ?? words(p)
      if (!value) continue
      text[name] = value
      const n = linesOf(p)
      if (n && !['number', 'remaining', 'badges', 'unwatched', 'count', 'rank'].includes(name)) lines[name] = n
      shows.push(name)
    }
    if (el.dataset.part === 'text') { text.text = words(el); const n = linesOf(el); if (n) lines.text = n }
    if (el.dataset.text !== undefined) { text.text = el.dataset.text; const n = linesOf(el); if (n) lines.text = n }

    // What state it is in.
    if (own(el, '[data-part=empty], .sdui-empty-state').length) e.state = 'empty'
    if (own(el, '.sdui-error').length) e.state = 'error'
    const grey = own(el, '.sdui-ph')
    if (el.getAttribute('aria-busy') === 'true' || own(el, '[aria-busy=true]').length) e.state = 'deferred'

    if (HELD.has(type)) e.cards = children.length
    if (el.dataset.cardStyle) e.cardStyle = el.dataset.cardStyle
    else if (HELD.has(type) && grey.length) e.cardStyle = ''

    // The size of its cards, off a card, a grey one, or where it has neither, the size one would have.
    if (COLLECTIONS.has(type) || type === 'SeasonList' || type === 'Credits') {
      const cs = getComputedStyle(el)
      const one = children[0] || grey[0]
      const asked = el.style.getPropertyValue('--card-w')
      if (asked) {
        e.cardWidth = points(parseFloat(asked), pt)
        const card = children.find((c) => !c.closest('.grown')) || grey[0]
        if (type === 'Grid') {
          // A grid's cards share its width out: each is the width asked for, or what its columns then leave.
          const gap = parseFloat(getComputedStyle(list || el).columnGap) / pt, n = list ? getComputedStyle(list).gridTemplateColumns.split(' ').length : 0
          if (!rows && card && Math.abs(width(card) - ((width(list!) + gap) / n - gap)) > 1) e.cardWidth = width(card)
        } else if (card && type !== 'SeasonList') e.cardWidth = width(card)
        const ar = /([\d.]+) \/ ([\d.]+)/.exec(cs.getPropertyValue('--sdui-card-ar'))
        const art = one?.querySelector('.poster, .sdui-person-art')
        const tall = art || (one && COLLECTIONS.has(type) ? one : null)
        // Its height goes with its width, as the page says.
        e.cardHeight = ar && tall && Math.abs(height(tall) / width(tall) - Number(ar[2]) / Number(ar[1])) > 0.015 ? height(tall) : ar ? Math.round(Number(e.cardWidth) * Number(ar[2]) / Number(ar[1])) : 0
      }
      const more = part('more')
      if (more) e.hasMore = true
    } else if (type === 'List' || type === 'NumberedRow') { if (part('more')) e.hasMore = true }
    if (COLLECTIONS.has(type)) {
      if (e.state === 'deferred') e.placeholders = grey.length
      const all = part('seeAll') || part('seeAllCard')
      if (all) { e.seeAll = all.getAttribute('href'); if (all.dataset.part === 'seeAllCard') e.seeAllCard = true }
      e.textSize = own(el, 'h2[data-part=title]')[0] ? size(own(el, 'h2[data-part=title]')[0]) : role('title')
      const row = own(el, '.row')[0]
      const peek = getComputedStyle(el).getPropertyValue('--peek')
      if (row && Number(peek)) {
        // What the row keeps free at its end when it scrolls along to a card, in cards: that much of the next one shows.
        const rs = getComputedStyle(row), cw = Number(e.cardWidth) * pt || parseFloat(el.style.getPropertyValue('--card-w'))
        if (cw) e.peek = Math.round((parseFloat(rs.scrollPaddingInlineEnd) - parseFloat(rs.columnGap)) / cw * 100) / 100
        // Chips have no one width to count it in: the row says how much it keeps.
        else e.peek = Number(peek)
      }
    }

    // Pictures.
    const drawnPictures = own(el, '*').concat(el).map(imageIn).filter(Boolean)
    const svg = own(el, 'svg').filter((s) => !s.closest('[data-fallback], [data-part], .play, [data-press]') && [el, null].includes(s.closest<HTMLElement>('button, a') === el ? el : s.closest('button, a')))
    if (drawnPictures.length) e.image = [...new Set(drawnPictures)].join(', ')
    else if (type === 'Card') { const icon = svg.map((s) => iconOf(s, [...icons])).find(Boolean); if (icon) e.image = `icon ${icon}` }

    // Progress, off the bar.
    const bar = part('progress')
    if (bar) e.progress = Math.round((bar.querySelector('i')!.getBoundingClientRect().width / bar.getBoundingClientRect().width) * 100)

    // Buttons, the main one with a star; those under More as well.
    const said1 = (b: Accessible) => (b.dataset.button === 'main' ? '*' : '') + (type === 'FilterBar' ? said(b.computedName) : words(b.querySelector('[data-part=title]') || b))
    // A search box's clear button is beside the field, which is what the box is drawn as.
    for (const b of type === 'SearchBox' ? Array.from(el.closest('form')?.querySelectorAll<Accessible>('[data-button]') || []) : own(el, '[data-button]').filter((x) => !x.classList.contains('sdui-clear'))) buttons.push(said1(b))
    // The rest are under More: open it, read them, close it.
    const pop = own(el, '[aria-haspopup=true]').find((b) => b.closest('.mp-pop'))
    if (pop) {
      pop.click(); await settle()
      for (const b of Array.from(document.querySelectorAll<Accessible>('[role=menu] [data-button]'))) buttons.push(said1(b))
      pop.click(); await settle()
    }

    switch (type) {
      case 'Page': delete e.cards; break
      // The golden layout leaves out a schedule's logos and preview picture, and that a slot's other lines are one line each.
      case 'TimeGrid': case 'TimeRow': delete e.image; break
      case 'TimeSlot': delete lines.subtitle; delete lines.details; break
      case 'Hero': {
        delete text.title; delete lines.title
        if (el.dataset.advance) text.autoAdvance = `${el.dataset.advance} s`
        e.cardWidth = 0
        e.peek = 0
        break
      }
      case 'Text': e.textSize = size(el); break
      case 'DetailHeader': e.textSize = part('title')?.querySelector('img') ? role('pageTitle') : size(part('title')); break
      case 'Credits': {
        e.textSize = part('title') ? size(part('title')) : role('heading')
        text.groups = own(el, '[data-credits-part]').map((g) => {
          const shown = g.querySelectorAll('[data-type=Card]').length, total = Number(g.dataset.total)
          return `${words(g.querySelector('.sdui-credits-sub')!)} ${shown}${total > shown ? ` of ${total}` : ''}`
        }).join(' · ')
        break
      }
      case 'KeyLegend': { const keys = own(el, '[data-key]'); text.keys = keys.map(words).join(' · '); e.textSize = size(keys[0]); break }
      case 'SearchBox': { const box = (el.matches('input') ? el : el.querySelector('input')) as HTMLInputElement; if (box.placeholder) text.placeholder = said(box.placeholder); if (box.value) text.query = box.value; break }
      case 'WidgetGrid': e.columns = formFactor === 'phone' ? Number(el.dataset.columns) : getComputedStyle(el).gridTemplateColumns.split(' ').length; break
      case 'Widget': text.kind = el.dataset.kind!; e.columns = formFactor === 'phone' ? Number(el.dataset.w) : Number(/span (\d+)/.exec(getComputedStyle(el).gridColumnEnd)?.[1]); e.cardHeight = Number(/span (\d+)/.exec(getComputedStyle(el).gridRowEnd)?.[1]) || Number(el.dataset.h); break
      // A grid with no cards draws no columns: it says how many it has.
      // The numbers a numbered row's items are drawn with.
      case 'NumberedRow': text.numbers = children.map((c) => words(c.querySelector('.sdui-row-num') || document.createElement('i'))).join(' '); break
      case 'Grid':
        e.columns = list && !rows ? getComputedStyle(list).gridTemplateColumns.split(' ').length : Number(el.dataset.columns) || 0
        if (rows) text.view = 'list'
        break
    }

    // What a press does is found out when everything has been read: a press can change the page.
    if (['Card', 'ListItem', 'Banner', 'Button', 'Tab', 'Image', 'Track', 'TimeSlot', 'Notice', 'SearchBox', 'Form'].includes(type) && !(parent?.dataset.type === 'Hero')) {
      presses.push(async () => {
        const find = () => document.querySelector<Accessible>(`[data-node="${CSS.escape(id)}"]`)
        if (!find()) { document.querySelector<HTMLElement>('[data-sheet] [aria-haspopup=dialog]')?.click(); await settle() }
        const now = find()
        if (!now) return
        const target = type === 'SearchBox' ? now.closest('form')?.querySelector('input') || now
          : type === 'Form' ? own(now, '[type=submit]')[0]
            : type === 'Notice' ? own(now, '[data-part=button]')[0]
              : now.matches('a, button, [tabindex]') ? now : own(now, '[data-press]')[0] || own(now, 'input, select, textarea, button, [role=switch]')[0]
        // A button that is off does nothing when pressed; what it is for is still said.
        const pressed = await press(target, type)
        const does = pressed || (target?.dataset.off ? `command ${target.dataset.off}` : '')
        if (does) e.action = does
      })
    }

    if (type === 'Card' && parent?.dataset.type !== 'Hero') {
      const order = ['rank', ...(CARD_STYLES[el.dataset.style || '']?.shows || ['title', 'subtitle'])]
      shows = [...new Set(shows)].sort((a, b) => order.indexOf(a) - order.indexOf(b))
      if (shows.length) e.shows = shows
    }
    const scope = type === 'Page' ? el.dataset.rootScope : el.dataset.scope
    if (scope) e.scope = scope

    if (type === 'Hero') {
      await hero(el, depth, e)
    } else if (type === 'Dock') {
      const bottom = !document.querySelector('[data-sheet]')
      text.placement = bottom ? 'bottom' : 'sheet'
      e.cardHeight = bottom ? height(el) : points(parseFloat(css.getPropertyValue('--sdui-dock-h')), pt)
      buttons.length = 0
      buttons.push(...children.filter((c) => c.dataset.type === 'Button').map((c) => words(c.querySelector('[data-part=title]')!)))
    }
    if (Object.keys(text).length) e.text = text
    if (Object.keys(lines).length) e.lines = lines
    if (buttons.length) e.buttons = buttons
    for (const k of ['cardWidth', 'cardHeight', 'columns', 'peek', 'placeholders']) if (!e[k]) delete e[k]
    if (type !== 'Hero') for (const c of children) await read(c, depth + 1, el)
  }

  // A spotlight shows one title at a time, so it is turned through them all.
  const hero = async (el: Accessible, depth: number, e: Read) => {
    delete e.image
    const first = inside(el)[0]?.dataset.node
    const box = el.getBoundingClientRect()
    const next = el.querySelector('.sdui-hero-next')
    if (next) e.peek = Math.round(next.getBoundingClientRect().width / (box.width - next.getBoundingClientRect().width) * 100) / 100
    const art = el.querySelector('[data-slide=now]')!.getBoundingClientRect()
    // The size of one slide (a sliver of the next may show beside it).
    const ar = /([\d.]+) \/ ([\d.]+)/.exec(getComputedStyle(el).getPropertyValue('--slide-ar'))
    if (ar) [e.cardWidth, e.cardHeight] = [Number(ar[1]), Number(ar[2])]
    if (ar && Math.abs(art.width / art.height - Number(ar[1]) / Number(ar[2])) > 0.02) e.cardHeight = Math.round(Number(ar[1]) * art.height / art.width)
    const dots = el.querySelectorAll<HTMLElement>('.dots [data-sdui-slide]')
    let count = 0
    for (;;) {
      const slide = inside(el)[0]
      if (!slide || (count && slide.dataset.node === first)) break
      await read(slide, depth + 1, el)
      const now = visible.at(-1)!
      const bg = el.querySelector('[data-slide=now]')
      const image = bg && imageIn(bg)
      if (image) now.image = image
      delete now.action
      count++
      if (!dots.length) break
      dots[count % dots.length].click()
      await settle()
    }
    e.cards = count
  }

  const sheetAware = async () => {
    await read(page as Accessible, 0, null)
    // A phone's Dock is a button that opens a sheet with the Dock in it, over the page.
    const opener = page.querySelector<HTMLElement>('[data-sheet] [aria-haspopup=dialog]')
    if (opener) {
      opener.click()
      await settle()
      const dock = document.querySelector<Accessible>('[role=dialog] [data-type=Dock]')
      if (dock) await read(dock, 1, null)
    }
  }
  await sheetAware()
  // The focus order: the stops in the order they are on the page (a dialog's after it).
  for (const f of [...page.querySelectorAll<HTMLElement>('[data-sdui-focus]'), ...document.querySelectorAll<HTMLElement>('[role=dialog] [data-sdui-focus]')]) if (!f.closest('[data-echo]')) focus.push({ el: f, id: f.dataset.sduiFocus! })
  for (const p of presses) await p()

  const groups: Record<string, string[]> = {}
  for (const { el, id } of focus) {
    const bar = el.parentElement!.closest<HTMLElement>('[data-nav-group], [role=tablist]')
    const owner = bar?.closest<HTMLElement>('[data-node]')
    if (owner && owner !== page && owner.dataset.node !== id) (groups[owner.dataset.node!] ||= []).push(id)
  }
  // The distance between sections: the one most of them keep.
  const sections = Array.from(page.children).filter((c) => c.hasAttribute('data-node') && (c as HTMLElement).dataset.type !== 'Dock' && (c as HTMLElement).offsetHeight > 0).map((c) => c.getBoundingClientRect())
  const gaps = sections.slice(1).map((r, i) => Math.round(r.top - sections[i].bottom)).filter((d) => d > 0)
  const gap = gaps.sort((a, b) => gaps.filter((x) => x === b).length - gaps.filter((x) => x === a).length)[0]
  const scope = page.dataset.pageScope
  return {
    page: {
      title: words(page.querySelector('h1')!), formFactor, breakpoint: cls('bp-'), density: cls('density-'),
      contentWidth: points(page.getBoundingClientRect().width, pt), sectionGap: points(gap ?? (parseFloat(css.rowGap) || parseFloat(css.getPropertyValue('--sdui-gap'))), pt), // one section: the gap the page keeps
      ...(scope ? { scope } : {}), ...(doc.layout?.shell ? { shell: doc.layout.shell } : {}),
    },
    visible,
    focus: { order: focus.map((f) => f.id), default: focus.find((f) => f.el.dataset.focusDefault !== undefined)?.id || '', ...(Object.keys(groups).length ? { groups } : {}) },
  }
}
