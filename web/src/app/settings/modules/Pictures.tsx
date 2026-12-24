// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The pictures a store has of a module (getStorePicture): a row to scroll along, each one opening large. They are
// behind the sign-in, so each is fetched as it comes into view and held as a blob address while the page is open.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { t } from '../../../i18n'
import { IconLeft, IconRight } from '../../../icons'
import { IconButton } from '../../../ui/Button'
import { Dialog } from '../../../ui/Overlay'
import { getStorePicture, type StoreModule, type StoreScreenshot } from '../../api/client.generated'
import { useSession } from '../../session'
import { Section } from '../../ui/parts'

type Shown = { url: string; label: string }

export function Pictures({ id, offer }: { id: string; offer: StoreModule }) {
  const [at, setAt] = useState<number | null>(null)
  // The pictures that have come, by their place in the row: the large view steps through these.
  const come = useRef(new Map<number, Shown>())
  const shown = at === null ? undefined : come.current.get(at)
  const step = (by: number) => {
    const places = [...come.current.keys()].sort((a, b) => a - b)
    if (at !== null && places.length) setAt(places[(places.indexOf(at) + by + places.length) % places.length])
  }
  // The arrow toward the end of the line goes on: the left one where the language reads right to left.
  const keys = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    e.preventDefault()
    step((e.key === 'ArrowRight') === (document.documentElement.dir !== 'rtl') ? 1 : -1)
  }
  const total = offer.screenshots.length
  if (!total) return null
  return (
    <Section title={t('Screenshots')}>
      <ul className="mod-shots">
        {offer.screenshots.map((s, i) => (
          // Picture 0 is the icon; the screenshots count from 1.
          <Picture key={`${offer.store}/${s.url}`} id={id} store={offer.store} index={i + 1} shot={s}
            label={s.caption || t('Picture {n} of {total}', { n: i + 1, total })} come={(one) => { come.current.set(i, one) }} open={() => setAt(i)} />
        ))}
      </ul>
      {shown && (
        <Dialog title={shown.label} size="wide" onClose={() => setAt(null)}>
          <div onKeyDown={keys}>
            <img className="mod-shot-large" src={shown.url} alt={shown.label} />
            {total > 1 && <p className="app-actions">
              <IconButton label={t('Previous')} hideTip className="mod-shot-step" onClick={() => step(-1)}><IconLeft /></IconButton>
              <IconButton label={t('Next')} hideTip className="mod-shot-step" autoFocus onClick={() => step(1)}><IconRight /></IconButton>
            </p>}
          </div>
        </Dialog>
      )}
    </Section>
  )
}

function Picture({ id, store, index, shot, label, come, open }: { id: string; store: string; index: number; shot: StoreScreenshot; label: string; come: (s: Shown) => void; open: () => void }) {
  const { http } = useSession()
  const ref = useRef<HTMLLIElement>(null)
  const [near, setNear] = useState(false)
  const [url, setUrl] = useState('')
  const [none, setNone] = useState(false)
  useEffect(() => {
    const el = ref.current
    if (!el || near) return
    if (!('IntersectionObserver' in window)) { setNear(true); return }
    const seen = new IntersectionObserver((all) => { if (all.some((e) => e.isIntersecting)) setNear(true) }, { rootMargin: '200px' })
    seen.observe(el)
    return () => seen.disconnect()
  }, [near])
  useEffect(() => {
    if (!near) return
    const stop = new AbortController()
    let made = ''
    getStorePicture(http, id, String(index), { store }, { signal: stop.signal }).then((r) => r.blob()).then(
      (b) => { if (!stop.signal.aborted) { made = URL.createObjectURL(b); come({ url: made, label }); setUrl(made) } },
      () => { if (!stop.signal.aborted) setNone(true) })
    return () => { stop.abort(); if (made) URL.revokeObjectURL(made); setUrl('') }
  }, [http, id, store, index, near])
  // A picture the store can't give is left out rather than shown broken.
  if (none) return null
  return (
    <li ref={ref}>
      <button type="button" className="mod-shot" aria-label={label} aria-haspopup="dialog" aria-busy={!url}
        style={{ aspectRatio: shot.width && shot.height ? `${shot.width} / ${shot.height}` : '16 / 9' }} onClick={() => { if (url) open() }}>
        {url && <img src={url} alt="" />}
      </button>
    </li>
  )
}
