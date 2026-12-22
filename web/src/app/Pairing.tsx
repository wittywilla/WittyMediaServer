// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { date, t } from '../i18n'
import { QrCode } from '../components/QrCode'
import { Button } from '../ui/Button'
import { claimPairing, LIMITS, startPairing, type Pairing as Started } from './api/client.generated'
import { Failed } from './api/http'
import { deviceName } from './device'
import { clock, nextPin } from './people/time'
import { useCountdown } from './people/useCountdown'
import { useSession } from './session'
import { useHeadingFocus, useTitle } from './ui/a11y'
import { Spinner, StandaloneCard } from './ui/parts'
import { why } from './words'

// Sign in with a phone: this page shows a code, and someone who is already signed in types it under Settings, Your
// account, Approve a device. The server signs this page in once they have. The secret that proves it asked stays here.

const EVERY = 3000

type Stage =
  | { is: 'starting' }
  | { is: 'waiting'; pairing: Started }
  // The server no longer knows the code: it ran out, or was refused, or was used. The stage says which, as far as is known.
  | { is: 'ended'; because: 'ran-out' | 'gone' | 'unfinished' | 'failed'; detail?: string }

export default function Pairing({ back }: { back: () => void }) {
  const { http, server, keep } = useSession()
  const [stage, setStage] = useState<Stage>({ is: 'starting' })
  // Something that went wrong while waiting, and may pass: the connection, or being asked to slow down.
  const [trouble, setTrouble] = useState('')
  // Shown beside the code, when the server asks for one: each answer brings the one for now.
  const [pin, setPin] = useState('')
  const alive = useRef(true)
  // When the PIN was last seen to change: from then on the next change can be counted down to.
  const seen = useRef({ pin: '', at: 0 })
  if (pin !== seen.current.pin) seen.current = { pin, at: seen.current.pin && pin ? Date.now() : 0 }
  // When the server says when the PIN ends, that is counted down to; else it is worked out from when it last changed.
  const [pinEnds, setPinEnds] = useState(0)
  const pinLeft = useCountdown(pin ? pinEnds || nextPin(seen.current.at, Date.now()) : 0)
  useTitle(t('Sign in with your phone'))
  useHeadingFocus(stage.is === 'ended' ? 'ended' : 'live', true)

  const start = useCallback(async () => {
    setStage({ is: 'starting' })
    setTrouble('')
    try {
      const pairing = await startPairing(http, { device: deviceName(navigator.userAgent, LIMITS.NewPairing.device.maxLength), platform: 'web' })
      if (alive.current) { setPin(pairing.pin ?? ''); setPinEnds(endOf(pairing)); setStage({ is: 'waiting', pairing }) }
    } catch (e) {
      if (alive.current) setStage({ is: 'ended', because: 'failed', detail: why(e) })
    }
  }, [http])
  useEffect(() => {
    alive.current = true
    void start()
    return () => { alive.current = false }
  }, [start])

  // Asks about once in three seconds, and only while the page can be seen: a hidden tab has nobody to tell.
  const pairing = stage.is === 'waiting' ? stage.pairing : null
  useEffect(() => {
    if (!pairing) return
    let stopped = false, busy = false, timer = 0
    const later = (ms: number) => { window.clearTimeout(timer); timer = window.setTimeout(ask, ms) }
    async function ask() {
      if (stopped || busy) return
      if (document.hidden) return // the page asks again when it is shown
      busy = true
      let next = EVERY
      try {
        const state = await claimPairing(http, pairing!.id, { secret: pairing!.secret })
        if (stopped) return
        setTrouble('')
        setPin(state.pin ?? '')
        setPinEnds(endOf(state))
        if (state.signedIn) {
          stopped = true
          await keep(state.signedIn)
          return
        }
        // Approved, yet nothing to sign in with: the server signs a pairing in once, so this one is used up.
        if (state.approved) { stopped = true; setStage({ is: 'ended', because: 'unfinished' }); return }
      } catch (e) {
        if (stopped) return
        if (e instanceof Failed && e.status === 404) {
          stopped = true
          setStage({ is: 'ended', because: Date.now() >= new Date(pairing!.expiresAt).getTime() ? 'ran-out' : 'gone' })
          return
        }
        // Anything else may pass: ask again, and say so.
        setTrouble(why(e))
        if (e instanceof Failed && e.wait) next = Math.max(next, e.wait * 1000)
      } finally {
        busy = false
      }
      if (!stopped) later(next)
    }
    const shown = () => { if (!document.hidden && !busy) later(0) }
    document.addEventListener('visibilitychange', shown)
    later(EVERY)
    return () => { stopped = true; window.clearTimeout(timer); document.removeEventListener('visibilitychange', shown) }
  }, [pairing, http, keep])

  // Escape goes back to the form, as a Back key does.
  useEffect(() => {
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape' && !e.defaultPrevented && !document.querySelector('[role=dialog]')) { e.preventDefault(); back() } }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [back])

  // Another device can't open an address that only means this one.
  const reachable = !/^(localhost|127\.|\[::1\])/.test(window.location.hostname)
  // The dash is only there to read the code by, and needn't be typed.
  const chars = pairing ? Array.from(pairing.code).filter((c) => c.trim()) : []
  const codeLeft = useCountdown(pairing ? Date.parse(pairing.expiresAt) : 0)
  return (
    <StandaloneCard server={server} className="pair-device">
      <h1>{t('Sign in with your phone')}</h1>
      {stage.is === 'starting' && <Spinner />}
      {pairing && (
        <>
          <p className="sa-lead">{t('On a device that is already signed in, open Settings, then Your account, then Approve a device, and type this code. Or scan the QR code with a phone that is signed in.')}</p>
          <div className="app-code">
            <span className="spec-code-chars" role="img" aria-label={t('Your code: {code}', { code: chars.filter((c) => c !== '-').join(' ') })}>{chars.map((c, i) => c === '-' ? <i key={i} aria-hidden="true" /> : <b key={i} aria-hidden="true">{c}</b>)}</span>
          </div>
          {pin && (
            <>
              <p className="sa-lead">{t('It then asks for this PIN, which changes every 30 seconds.')}</p>
              <div className="app-code">
                <span className="spec-code-chars" role="img" aria-label={t('Your PIN: {pin}', { pin: Array.from(pin).join(' ') })}>{Array.from(pin).map((c, i) => <b key={i} aria-hidden="true">{c}</b>)}</span>
              </div>
              {/* Not a live region: it would be read out each second. */}
              {pinLeft > 0 && <p className="sa-foot">{t('A new PIN in {time}.', { time: clock(pinLeft) })}</p>}
            </>
          )}
          {reachable && <div className="app-qr"><QrCode text={`${window.location.origin}/pair#${pairing.code}`} label={t('QR code that opens this server with the code filled in')} /></div>}
          <p className="sa-lead" role="status">{trouble || t('Waiting for it to be approved…')}</p>
          <p className="sa-foot">{t('The code works until {time}.', { time: date(pairing.expiresAt, { timeStyle: 'short' }) })}{codeLeft > 0 && <> <span aria-hidden="true">{clock(codeLeft)}</span></>}</p>
        </>
      )}
      {stage.is === 'ended' && (
        <>
          <p className="sa-lead" role="alert">{stage.detail || ENDED[stage.because]()}</p>
          <div className="sa-actions"><Button variant="primary" size="big" onClick={() => void start()}>{t('Get a new code')}</Button></div>
        </>
      )}
      <div className="sa-links"><button type="button" className="sa-text-btn" onClick={back}>{t('Back to the sign-in page')}</button><Link to="/help" className="sa-text-btn">{t('Help')}</Link><Link to="/legal" className="sa-text-btn">{t('Legal')}</Link></div>
    </StandaloneCard>
  )
}

/** When the PIN shown now ends, where the server says so (pinExpiresAt); 0 where it doesn't. */
function endOf(said: object): number {
  const at = Date.parse((said as { pinExpiresAt?: string }).pinExpiresAt ?? '')
  return Number.isFinite(at) ? at : 0
}

// Said in the app's words, when it is shown.
const ENDED = {
  'ran-out': () => t('That took too long, so the code has expired.'),
  gone: () => t('The code has ended. It may have been refused on the other device.'),
  unfinished: () => t('The code was approved, but this device couldn’t be signed in with it.'),
  failed: () => t('This device couldn’t ask the server for a code.'),
}
