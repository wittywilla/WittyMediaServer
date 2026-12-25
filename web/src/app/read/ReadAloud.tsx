// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A book read aloud: someone records themselves turning the pages, and whoever listens has the pages turned for them.
// A strip over the foot of the reader, so the book stays in sight and in use.
import { useCallback, useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { beginReadAloud, changeReadAloud, deleteReadAloud, getReadAloudSoundPath, listReadAlouds, sendReadAloudSound, type ReadAloud, type ReadAloudList } from '../api/client.generated'
import { BASE } from '../api/http'
import { useSession } from '../session'
import { why } from '../words'
import { dropRecording, keepRecording, waitingFor, type Waiting } from './readAloudKept'
import { addTurn, pageAt, type Turn } from './readAloudModel'
import { onReaderPlace, placeOfBook } from './readPlace'
import './read-aloud.css'

const clock = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, '0')}`
/** Whether this browser can record here: it needs a microphone, and an https address. */
const canRecord = () => !!navigator.mediaDevices?.getUserMedia && typeof MediaRecorder !== 'undefined'

export function ReadAloudStrip({ item, turnTo, onClose }: { item: string; turnTo: (positionMs: number) => void; onClose: () => void }) {
  const { http } = useSession()
  const [list, setList] = useState<ReadAloudList | null>(null)
  const [waiting, setWaiting] = useState<Waiting[]>([])
  const [recording, setRecording] = useState<number | null>(null)
  const [now, setNow] = useState(0)
  const [hearing, setHearing] = useState<ReadAloud | null>(null)
  const [busy, setBusy] = useState(false)
  const recorder = useRef<MediaRecorder | null>(null)
  const turned = useRef<number | undefined>(undefined)

  const read = useCallback(() => {
    listReadAlouds(http, item).then(setList, (e: unknown) => toast(why(e), { tone: 'danger' }))
    waitingFor(item).then(setWaiting, () => {})
  }, [http, item])
  useEffect(read, [read])

  const send = async (w: Waiting) => {
    setBusy(true)
    try {
      await changeReadAloud(http, item, w.id, { turns: w.turns })
      await sendReadAloudSound(http, item, w.id, w.sound, 'application/octet-stream')
      await dropRecording(w.id)
      toast(t('Saved. It can be heard now.'), { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false); read() }
  }

  const start = async () => {
    let stream: MediaStream
    try { stream = await navigator.mediaDevices.getUserMedia({ audio: true }) } catch { toast(t('The microphone couldn’t be used. Allow it for this site, then try again.'), { tone: 'danger' }); return }
    const parts: Blob[] = []
    const rec = new MediaRecorder(stream)
    const began = performance.now()
    let turns: Turn[] = [{ atMs: 0, positionMs: placeOfBook(item) }]
    const stop = onReaderPlace((of, positionMs) => { if (of === item) turns = addTurn(turns, Math.round(performance.now() - began), positionMs) })
    const tick = window.setInterval(() => setRecording(performance.now() - began), 500)
    rec.ondataavailable = (e) => { if (e.data.size) parts.push(e.data) }
    rec.onstop = () => {
      stop(); window.clearInterval(tick); stream.getTracks().forEach((track) => track.stop()); recorder.current = null; setRecording(null)
      if (!parts.length) return
      void (async () => {
        try {
          const made = await beginReadAloud(http, item, {})
          const w = { item, id: made.id, sound: new Blob(parts, { type: rec.mimeType }), turns }
          await keepRecording(w).catch(() => { /* sent all the same */ })
          await send(w)
        } catch (e) { toast(why(e), { tone: 'danger' }) }
      })()
    }
    recorder.current = rec
    setHearing(null)
    setRecording(0)
    rec.start(1000)
  }
  // Leaving the book ends the recording, and what was said is kept.
  useEffect(() => () => { if (recorder.current?.state === 'recording') recorder.current.stop() }, [])

  const heard = (ms: number) => {
    setNow(ms)
    const to = hearing && pageAt(hearing.turns, ms)
    if (to !== undefined && to !== null && to !== turned.current) { turned.current = to; turnTo(to) }
  }
  const remove = async (r: ReadAloud) => {
    if (!await ask({ title: t('Delete this reading?'), body: t('The recording is deleted for good.'), confirm: t('Delete'), danger: true })) return
    try { await deleteReadAloud(http, item, r.id); await dropRecording(r.id).catch(() => {}); if (hearing?.id === r.id) setHearing(null); read() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const share = async (r: ReadAloud) => {
    try { await changeReadAloud(http, item, r.id, { forEveryone: !r.forEveryone }); read() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  return (
    <section className="ra-strip" aria-label={t('Read aloud')}>
      <div className="ra-head">
        <h2>{t('Read aloud')}</h2>
        {recording === null && canRecord() && <Button size="sm" variant="primary" busy={busy} onClick={() => void start()}>{t('Record me reading')}</Button>}
        <Button size="sm" variant="ghost" onClick={onClose} disabled={recording !== null}>{t('Close')}</Button>
      </div>
      {recording !== null && (
        <div className="ra-row" role="status">
          <span className="ra-dot" aria-hidden="true" />
          <span className="ra-name">{t('Recording {time}. Turn the pages as you read.', { time: clock(recording) })}</span>
          <Button size="sm" variant="primary" autoFocus onClick={() => recorder.current?.stop()}>{t('Stop')}</Button>
        </div>
      )}
      {recording === null && (
        <ul className="ra-list">
          {waiting.map((w) => (
            <li key={w.id} className="ra-row"><span className="ra-name">{t('A recording not sent yet')}</span>
              <Button size="sm" busy={busy} onClick={() => void send(w)}>{t('Send again')}</Button></li>
          ))}
          {list?.readAlouds.filter((r) => r.durationMs !== undefined).map((r) => (
            <li key={r.id} className="ra-row">
              <span className="ra-name"><bdi>{r.name}</bdi> <span className="muted">{clock(r.durationMs!)}</span></span>
              <Button size="sm" aria-pressed={hearing?.id === r.id} onClick={() => { turned.current = undefined; setNow(0); setHearing(hearing?.id === r.id ? null : r) }}>{hearing?.id === r.id ? t('Stop') : t('Listen')}</Button>
              {r.mine && list.mayShare && <Button size="sm" variant="ghost" aria-pressed={r.forEveryone} onClick={() => void share(r)}>{t('For everyone')}</Button>}
              {r.mine && <Button size="sm" variant="ghost" onClick={() => void remove(r)}>{t('Delete')}</Button>}
            </li>
          ))}
          {list && !list.readAlouds.some((r) => r.durationMs !== undefined) && !waiting.length && (
            <li className="muted" role="status">{canRecord() ? t('Nobody has read this aloud yet.') : t('Nobody has read this aloud yet. Recording needs a microphone and an https address.')}</li>
          )}
        </ul>
      )}
      {hearing && recording === null && (
        <audio className="ra-audio" controls autoPlay src={BASE + getReadAloudSoundPath(item, hearing.id)}
          aria-label={t('{name}, {time}', { name: hearing.name, time: clock(now) })}
          onTimeUpdate={(e) => heard(e.currentTarget.currentTime * 1000)} onSeeked={(e) => heard(e.currentTarget.currentTime * 1000)} />
      )}
    </section>
  )
}

/** The button for the reader's bar and the strip it opens. */
export function ReadAloudButton({ item, turnTo }: { item: string; turnTo: (positionMs: number) => void }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button variant="ghost" size="sm" aria-expanded={open} onClick={() => setOpen((on) => !on)}>{t('Read aloud')}</Button>
      {open && <ReadAloudStrip item={item} turnTo={turnTo} onClose={() => setOpen(false)} />}
    </>
  )
}
