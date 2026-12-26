// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Reads a QR code with the camera, in the page itself.
import { useEffect, useRef, useState } from 'react'
import { t } from '../i18n'
import { Button } from './Button'

type Detector = { detect: (from: HTMLVideoElement) => Promise<{ rawValue: string }[]> }
const detector = () => (window as unknown as { BarcodeDetector?: new (o: { formats: string[] }) => Detector }).BarcodeDetector
/** Browsers give the camera only to a page that came over HTTPS or from this computer, and not all of them read codes. */
export const canScan = () => !!detector() && !!navigator.mediaDevices

/** The camera, until it sees a code that `takes` wants. */
export function Scanner({ takes, found, close }: { takes: (text: string) => boolean; found: (text: string) => void; close: () => void }) {
  const video = useRef<HTMLVideoElement>(null)
  const [problem, setProblem] = useState('')
  const tell = useRef({ takes, found })
  tell.current = { takes, found }
  useEffect(() => {
    let stream: MediaStream | undefined
    let over = false
    let timer = 0
    const Reader = detector()
    const start = async () => {
      if (!Reader) return
      stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' }, audio: false })
      const el = video.current
      if (over || !el) { stream.getTracks().forEach((x) => x.stop()); return }
      el.srcObject = stream
      await el.play()
      const reader = new Reader({ formats: ['qr_code'] })
      const look = async () => {
        if (over) return
        const hit = (await reader.detect(el).catch(() => [])).find((c) => tell.current.takes(c.rawValue))
        if (over) return
        if (hit) tell.current.found(hit.rawValue); else timer = window.setTimeout(() => void look(), 250)
      }
      void look()
    }
    start().catch(() => { if (!over) setProblem(t('The camera can’t be used here. Paste the code instead.')) })
    return () => { over = true; window.clearTimeout(timer); stream?.getTracks().forEach((x) => x.stop()) }
  }, [])
  return (
    <div className="away-scan">
      {problem ? <p className="error" role="alert">{problem}</p> : <video ref={video} muted playsInline aria-label={t('The camera’s picture')} />}
      <Button size="sm" autoFocus onClick={close}>{t('Paste it instead')}</Button>
    </div>
  )
}
