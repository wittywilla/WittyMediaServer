// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A chapter's text, made safe to put in the app's own page: a new tree built only of elements and attributes on a list.
// Nothing of the book's runs, styles the app, or loads from anywhere but this book.

import { getReaderChapterPath } from '../api/client.generated'
import { BASE } from '../api/http'

const KEEP = new Set(('p div span h1 h2 h3 h4 h5 h6 a em strong b i u s sub sup br hr ul ol li dl dt dd blockquote q cite code pre kbd samp ' +
  'table thead tbody tfoot tr td th caption figure figcaption img section article aside header footer nav small big ruby rt rp abbr mark svg image').split(' '))
const DROP = new Set('script style iframe frame object embed head template noscript link meta title form input button select textarea audio video'.split(' '))
const PLAIN = ['alt', 'colspan', 'rowspan', 'lang', 'dir', 'title', 'viewbox', 'preserveaspectratio', 'width', 'height']
const SVG = 'http://www.w3.org/2000/svg'

// The server names a book's own pictures wkres:<path>.
function source(item: string, value: string): string | null {
  if (value.startsWith('wkres:')) {
    let path = value.slice(6)
    try { path = decodeURIComponent(path) } catch { /* as it is */ }
    return BASE + getReaderChapterPath(item, { path })
  }
  return /^data:image\/(png|jpeg|gif|webp);/i.test(value) ? value : null
}

export function chapterNodes(html: string, item: string): DocumentFragment {
  const from = new DOMParser().parseFromString(html, 'text/html')
  const out = document.createDocumentFragment()
  const copy = (node: Node, into: Node, depth: number) => {
    if (node.nodeType === Node.TEXT_NODE) { into.appendChild(document.createTextNode(node.textContent ?? '')); return }
    if (node.nodeType !== Node.ELEMENT_NODE || depth > 200) return
    const el = node as Element
    const tag = el.localName.toLowerCase()
    if (DROP.has(tag)) return
    let to = into
    if (KEEP.has(tag)) {
      const made = tag === 'svg' || tag === 'image' ? document.createElementNS(SVG, tag) : document.createElement(tag)
      for (const a of Array.from(el.attributes)) {
        const name = a.name.toLowerCase()
        if (PLAIN.includes(name)) made.setAttribute(a.name, a.value)
        else if (name === 'id') made.setAttribute('data-id', a.value)
        else if (tag === 'a' && name === 'href') { made.setAttribute('data-href', a.value); made.setAttribute('href', '#') }
        else if ((tag === 'img' && name === 'src') || (tag === 'image' && (name === 'href' || name === 'xlink:href'))) {
          const src = source(item, a.value)
          if (src) made.setAttribute(tag === 'img' ? 'src' : 'href', src)
        }
      }
      if (tag === 'img' && !made.hasAttribute('alt')) made.setAttribute('alt', '')
      into.appendChild(made)
      to = made
    }
    el.childNodes.forEach((c) => copy(c, to, depth + 1))
  }
  from.body.childNodes.forEach((c) => copy(c, out, 0))
  return out
}

/** The range of `quote` (with what comes before it) in a chapter's text, or null. */
export function findQuote(root: Element, quote: string, prefix: string): Range | null {
  const nodes: Text[] = []
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
  let all = ''
  const starts: number[] = []
  for (let n = walk.nextNode(); n; n = walk.nextNode()) { starts.push(all.length); nodes.push(n as Text); all += (n as Text).data }
  let at = all.indexOf(prefix + quote)
  at = at >= 0 ? at + prefix.length : all.indexOf(quote)
  if (at < 0 || !quote) return null
  const place = (offset: number): [Text, number] => {
    let i = starts.length - 1
    while (i > 0 && starts[i] >= offset) i--
    return [nodes[i], offset - starts[i]]
  }
  const range = document.createRange()
  range.setStart(...place(at))
  range.setEnd(...place(at + quote.length))
  return range
}
