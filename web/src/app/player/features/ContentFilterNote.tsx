// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The profile's content filters at work (contentFilters.ts says what to do), with a short note. A skip or a mute says
// only that it happened: never what was there, nor the file's label. A warning names the kind.

import { useEffect, useRef, useState, type RefObject } from 'react'
import { t } from '../../../i18n'
import { mutedKept } from '../../music/prefs'
import { getMyPreferences, type PlaybackFilter } from '../../api/client.generated'
import type { Http } from '../../api/http'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { CATEGORIES } from '../../settings/server/skip.fields'
import { contentStep, type ContentStep } from './contentFilters'

const NOTE_MS = 8000

export function ContentFilterNote({ http, filters, now, duration, live, docked, maySteer, video, seek }: {
  http: Http
  filters: PlaybackFilter[]
  now: number
  duration: number
  /** The clock can be believed: not loading, not being dragged. A paused picture counts, so a jump into a part is not shown. */
  live: boolean
  docked: boolean
  maySteer: boolean
  video: RefObject<HTMLVideoElement | null>
  seek: (to: number) => void
}) {
  const { value: prefs, reload } = useReload(() => getMyPreferences(http))
  useChanges(['me'], reload)
  const [warn, setWarn] = useState<ContentStep['warn']>(null)
  const [done, setDone] = useState<{ words: 'skipped' | 'muted' | 'unmarked'; at: number } | null>(null)
  // The mute this holds: the element, how it was, and what the device kept then.
  const held = useRef<{ element: HTMLVideoElement; before: boolean; kept: boolean } | null>(null)
  const sought = useRef({ to: -1, at: 0 })
  const told = useRef(false)

  // As it was before, unless the person pressed mute or unmute since: then what they chose.
  const letGo = () => {
    const h = held.current
    if (!h) return
    held.current = null
    h.element.muted = mutedKept() !== h.kept ? mutedKept() : h.before
  }
  useEffect(() => letGo, []) // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!prefs || !live) return
    // Someone who counts on the filters is told when there is nothing for them to act on.
    if (!told.current && !filters.length && Object.values(prefs.contentFilters).some((c) => c.action !== 'off')) {
      told.current = true
      setDone({ words: 'unmarked', at: Date.now() })
    }
    const step = contentStep(filters, prefs.contentFilters, { now, duration, maySteer })
    const element = video.current
    if (!step.mute) {
      // "Part muted" goes soon after the sound is back.
      if (held.current) setDone((d) => (d?.words === 'muted' ? { words: 'muted', at: Math.min(d.at, Date.now() - NOTE_MS + 2000) } : d))
      letGo()
    }
    else if (element && !held.current) {
      held.current = { element, before: element.muted, kept: mutedKept() }
      element.muted = true
      setDone({ words: 'muted', at: Date.now() })
    }
    setWarn(step.warn)
    // Out of every part to skip: the next one is asked for at once, so seeking back in does not play it.
    if (step.skipTo === null) { sought.current.to = -1; return }
    // A party's room takes a moment to move everyone: it is not asked again meanwhile.
    if (sought.current.to === step.skipTo && Date.now() - sought.current.at < 2000) return
    sought.current = { to: step.skipTo, at: Date.now() }
    seek(step.skipTo)
    setDone({ words: 'skipped', at: Date.now() })
  }, [now, live, prefs, filters]) // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!done) return
    const id = setTimeout(() => setDone(null), Math.max(0, done.at + NOTE_MS - Date.now()))
    return () => clearTimeout(id)
  }, [done])

  const what = warn?.kinds.map((k) => CATEGORIES.find((c) => c.key === k)?.title()).join(', ')
  // The region stays in the page so the note's words are read out when it appears.
  return (
    <div className="pbk pbk-note pbk-content" role="status" aria-live="polite">
      {!docked && (done || warn) && (
        <div className="pbk-said">
          {done && <span>{done.words === 'skipped' ? t('Part skipped') : done.words === 'muted' ? t('Part muted') : t('No marks for this video, so nothing is filtered')}</span>}
          {warn && <span>{warn.inside ? t('Content warning: {what}', { what: what! }) : t('Coming up: {what}', { what: what! })}</span>}
        </div>
      )}
    </div>
  )
}
