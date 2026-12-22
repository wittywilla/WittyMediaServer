// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Waiting for the server while it starts again, and noticing work that sends no events.
import { useEffect, useRef, useState } from 'react'
import { t } from '../i18n'
import { Notice } from '../ui/Notice'
import { getHealth } from './api/client.generated'
import { useSession } from './session'
import { Bar } from './ui/parts'

/** Runs `run` every `ms` while `on`, and not while nobody is looking. */
export function useWhile(on: boolean, ms: number, run: () => void) {
  const now = useRef(run)
  now.current = run
  useEffect(() => {
    if (!on) return
    const timer = window.setInterval(() => { if (!document.hidden) now.current() }, ms)
    return () => window.clearInterval(timer)
  }, [on, ms])
}

/** Which start of the server this page was opened on: each has its own word. Undefined until it has said. */
export function useInstance(): string | undefined {
  const { http } = useSession()
  const [instance, setInstance] = useState<string>()
  useEffect(() => { getHealth(http).then((h) => setInstance(h.instance), () => { /* it has gone away once, which counts too */ }) }, [http])
  return instance
}

const EVERY_MS = 2000
const LONG_MS = 3 * 60_000

/** Shown once the server was asked to start again. When another start answers, the app is loaded afresh at `to`. */
export function Restarting({ before, words, to }: { before?: string; words: string; to: string }) {
  const { http } = useSession()
  const [long, setLong] = useState(false)
  const begun = useRef(Date.now())
  const gone = useRef(false)
  const look = () => {
    if (Date.now() - begun.current > LONG_MS) setLong(true)
    getHealth(http).then((h) => { if (before ? h.instance !== before : gone.current) window.location.assign(to) }, () => { gone.current = true })
  }
  useWhile(true, EVERY_MS, look)
  if (long) return <Notice tone="warn" title={t('The server hasn’t come back yet')}>{t('Start WittyMediaServer again on its own computer. This page goes on by itself once it answers.')}</Notice>
  return (
    <div className="app-pad" role="status">
      <p>{words} {t('This page goes on by itself once it answers.')}</p>
      <Bar label={t('Waiting for the server')} />
    </div>
  )
}
