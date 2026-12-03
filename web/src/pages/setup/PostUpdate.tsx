// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { announce } from '../../a11y'
import { StandaloneCard } from '../../components/StandaloneCard'
import { forgetModuleChoices } from '../../components/ModuleChoiceBanner'
import { IconPlug } from '../../icons'
import { Button, LoadError, Spinner, Switch } from '../../ui'
import { type Failure } from '../settings/store/storeApi'
import { installAndWait } from './install'
import { canKeepOff, keepsData, keptOffWords, keptWords, leftWords, mainLabel, mainOf, rowWords, safeLink, staleLook, stepsFor, updatable, type ModuleChoice, type PostUpdateView, type StepId } from './postUpdateModel'
import { checkCatalogue, finishPostUpdate, keepModuleOff, loadPostUpdate, removeModule, saveWhatsNewHidden } from './postUpdateApi'
import { date, t, tx } from '../../i18n'
import './postupdate.css'

// Post-update setup, at /setup/update: a standalone page an administrator goes through after the server updates
// across a minor version (0.8 → 0.9). Step 1, Modules, can't be skipped: every module the server won't run is updated,
// switched or removed. Step 2, What's new, is optional, and each admin can turn it off. Until it's finished, everyone
// else sees the waiting page (components/PostUpdateWait.tsx). At /setup/modules the same Modules step opens on its
// own, for a module that broke later (alone: true).

type Busy = { id: string; what: 'update' | 'remove' | 'keep' } | null

function Picture({ m }: { m: ModuleChoice }) {
  const [broken, setBroken] = useState(false)
  if (broken || !/^[a-z0-9-]+$/.test(m.id)) return <span className="pu-glyph" aria-hidden="true"><IconPlug /></span>
  return <img className="pu-icon" src={`/module-icons/${m.id}.png`} alt="" width={36} height={36} decoding="async" onError={() => setBroken(true)} />
}

export default function PostUpdate({ alone }: { alone?: boolean }) {
  const nav = useNavigate()
  const [view, setView] = useState<PostUpdateView | null>(null)
  const [failed, setFailed] = useState(false)
  const [step, setStep] = useState<StepId>('modules')
  const [busy, setBusy] = useState<Busy>(null)
  const [all, setAll] = useState(false)
  const [failures, setFailures] = useState<Record<string, Failure>>({})
  // Libraries Remove left waiting for their module, said once each until the step is done.
  const [kept, setKept] = useState<{ name: string; libraries: string[] }[]>([])
  const [finishing, setFinishing] = useState(false)
  const [finishErr, setFinishErr] = useState('')
  const [hidden, setHidden] = useState(false)
  const steps = useRef<StepId[]>(['modules'])

  const refresh = useCallback(async () => {
    try {
      const v = await loadPostUpdate()
      setView(v)
      setHidden(v.whatsNewHidden)
      // The steps are fixed once seen: turning What's new off on its own step doesn't make it vanish under the admin.
      if (steps.current.length === 1) steps.current = stepsFor(v)
      setFailed(false)
      return v
    } catch { setFailed(true); return null }
  }, [])
  // The step reads the catalogue when it opens on an old look, and again before it is left (Finish), so a version made
  // for this server published meanwhile shows as Update rather than only Remove. Check again does it by hand.
  const [looking, setLooking] = useState(false)
  const lookAgain = useCallback(async () => {
    setLooking(true)
    await checkCatalogue().catch(() => { /* the rows say offline when it can't be reached */ })
    const v = await refresh()
    setLooking(false)
    return v
  }, [refresh])
  useEffect(() => {
    let gone = false
    void (async () => {
      const v = await refresh()
      if (v && !gone && v.modules.length > 0 && staleLook(v.checkedAt, Date.now())) await lookAgain()
    })()
    return () => { gone = true }
  }, [refresh, lookAgain])
  // Continue on the Modules step: one more look first (a look younger than a minute is reused). When it finds a version
  // for a module that was kept off, the step stays, with Update on it.
  const leaveModules = async () => {
    if (view && view.modules.length > 0) {
      const v = await lookAgain()
      if (v && v.left > 0) { announce(t('A version for this server was just found. It is on the list.')); return }
    }
    if (steps.current.includes('whatsnew') && !alone) setStep('whatsnew'); else void finish()
  }

  // to: where to go once it's finished ("Show me" on a card opens its page).
  const finish = useCallback(async (to = '/') => {
    if (alone) { forgetModuleChoices(); nav(to, { replace: true }); return }
    setFinishing(true); setFinishErr('')
    try {
      await finishPostUpdate()
      announce(t('Setup is finished. Everyone can use the server again.'))
      location.assign(to) // a fresh start: everything the app asks for answers again
    } catch (e) {
      setFinishErr(e instanceof Error ? e.message : String(e))
      setFinishing(false)
      void refresh()
    }
  }, [alone, nav, refresh])

  // Nothing to choose: say so for a moment, then go on by itself; unless Remove kept a library, which the admin reads
  // first, and Continue moves on.
  const nothing = !!view && view.modules.length === 0 && step === 'modules' && kept.length === 0
  useEffect(() => {
    if (!nothing) return
    const id = setTimeout(() => { if (steps.current.includes('whatsnew')) setStep('whatsnew'); else void finish() }, 1500)
    return () => clearTimeout(id)
  }, [nothing, finish])

  async function update(m: ModuleChoice) {
    setBusy({ id: m.id, what: 'update' })
    setFailures((f) => { const n = { ...f }; delete n[m.id]; return n })
    const res = await installAndWait(m.id, m.name)
    if (!res.ok && res.failure) setFailures((f) => ({ ...f, [m.id]: res.failure! }))
    else announce(t('{name} is updated', { name: m.name }))
    setBusy(null)
    await refresh()
  }
  async function remove(m: ModuleChoice) {
    setBusy({ id: m.id, what: 'remove' })
    try {
      const libraries = await removeModule(m.id)
      announce(t('{name} is removed', { name: m.name }))
      if (libraries.length) setKept((k) => [...k, { name: m.name, libraries }])
    } catch (e) {
      setFailures((f) => ({ ...f, [m.id]: { kind: 'remove', title: t('Not removed'), message: e instanceof Error ? e.message : String(e), try: [] } }))
    }
    setBusy(null)
    await refresh()
  }
  async function keepOff(m: ModuleChoice) {
    setBusy({ id: m.id, what: 'keep' })
    try {
      setView(await keepModuleOff(m.id))
      announce(t('{name} is kept off for now', { name: m.name }))
    } catch (e) {
      setFailures((f) => ({ ...f, [m.id]: { kind: 'remove', title: t('Not kept off'), message: e instanceof Error ? e.message : String(e), try: [] } }))
    }
    setBusy(null)
  }
  async function updateAll() {
    if (!view) return
    setAll(true)
    for (const m of view.modules.filter((c) => mainOf(c) !== 'remove')) await update(m)
    setAll(false)
  }

  if (failed && !view) return <StandaloneCard page label={t('Finish setting up')}><LoadError what={t('post-update setup')} onRetry={() => void refresh()} /></StandaloneCard>
  if (!view) return <StandaloneCard page label={t('Finish setting up')}><Spinner /></StandaloneCard>

  // What still holds setup up: a module kept off for now no longer does, though its row stays.
  const left = view.left
  const working = !!busy || all
  const stepNo = steps.current.indexOf(step) + 1

  return (
    <StandaloneCard page wide label={t('Finish setting up')} className="pu-card" foot={steps.current.length > 1 ? t('Step {n} of {count}', { n: stepNo, count: steps.current.length }) : undefined}>
      {step === 'modules' ? (
        <>
          <div className="pu-head">
            <h1>{alone ? t('Modules that need your choice') : t('Updated to {version}', { version: view.version })}</h1>
            <p className="sa-lead">{alone
              ? t('These modules are turned off until you update or remove them.')
              : t('Before anyone can use the server, update or remove the modules made for an older version.')}</p>
          </div>
          {view.modules.length === 0 ? (
            <p className="pu-ready" role="status">{leftWords(0)}</p>
          ) : (
            <>
              {updatable(view.modules) > 1 && (
                <div className="pu-all"><Button onClick={() => void updateAll()} busy={all} disabled={working}>{t('Update all')}</Button></div>
              )}
              <ul className="pu-list" aria-label={t('Modules that need a choice')}>
                {view.modules.map((m) => {
                  const main = mainOf(m)
                  const f = failures[m.id]
                  const mine = busy?.id === m.id
                  return (
                    <li key={m.id} className="pu-row" data-module={m.id} data-situation={m.situation} data-kept-off={m.keptOff ? '' : undefined}>
                      <Picture m={m} />
                      <div className="pu-text">
                        <div className="pu-name"><b>{m.name}</b> <span className="muted">{m.version}</span></div>
                        <div className="pu-words">{f ? <span className="pu-fail" role="alert">{tx(f.title)}: {tx(f.message)}</span> : m.keptOff ? keptOffWords(m.name) : rowWords(m)}</div>
                        <div className="pu-keeps" id={`pu-keeps-${m.id}`}>{keepsData(m.name)}</div>
                      </div>
                      <div className="pu-actions">
                        {main !== 'remove' && (
                          <Button variant="primary" busy={mine && busy?.what === 'update'} disabled={working} onClick={() => void update(m)}>
                            {f ? t('Try again') : mainLabel(m)}
                          </Button>
                        )}
                        {m.situation === 'offline' && (
                          <Button disabled={working} onClick={() => void refresh()}>{t('Try again')}</Button>
                        )}
                        {canKeepOff(m) && (
                          <Button busy={mine && busy?.what === 'keep'} disabled={working} onClick={() => void keepOff(m)}>{t('Keep it off for now')}</Button>
                        )}
                        <Button variant={main === 'remove' ? 'primary' : 'ghost'} busy={mine && busy?.what === 'remove'} disabled={working}
                          aria-describedby={`pu-keeps-${m.id}`} onClick={() => void remove(m)}>{t('Remove')}</Button>
                      </div>
                    </li>
                  )
                })}
              </ul>
            </>
          )}
          {kept.length > 0 && <ul className="pu-kept" aria-live="polite">{kept.map((k) => <li key={k.name}>{keptWords(k.name, k.libraries)}</li>)}</ul>}
          {finishErr && <p className="pu-fail" role="alert">{finishErr}</p>}
          <div className="sa-actions">
            <Button variant="primary" disabled={left > 0 || working} busy={finishing}
              onClick={() => void leaveModules()}>
              {alone ? t('Done') : t('Continue')}
            </Button>
            {/* How many are left, and when the server last looked at the catalogue, with Check again: one line, so the
                card still fits without scrolling. */}
            {view.modules.length > 0 && (
              <p className="pu-left" data-last-looked>
                <span aria-live="polite">{left > 0 ? leftWords(left) + ' · ' : ''}</span>
                {/* While it looks, the line says so in place of the time, so the card doesn't grow. */}
                {looking
                  ? <span className="pu-looking-now" role="status" data-looking>{t('Looking for versions made for this server…')}{' '}</span>
                  : <span className="pu-look-time">{view.checkedAt ? t('Last looked {time}', { time: date(view.checkedAt, { timeStyle: 'short' }) }) : t('Not looked yet')}{' '}</span>}
                <button type="button" className="sa-text-btn pu-look-btn" disabled={working || looking} onClick={() => void lookAgain()}>{t('Check again')}</button>
              </p>
            )}
          </div>
        </>
      ) : (
        <>
          <div className="pu-head">
            <h1>{t("What's new")}</h1>
            <p className="sa-lead">{t('A few things this version brings.')}</p>
          </div>
          <ul className="pu-cards" aria-label={t("What's new")}>
            {view.whatsNew.map((c) => (
              <li key={c.version + c.id} className="pu-new">
                {c.image && safeLink(c.image) && <img src={c.image} alt="" loading="lazy" />}
                <h2>{tx(c.title)}</h2>
                <p>{tx(c.body)}</p>
                {safeLink(c.link) && <a className="sa-text-btn" href={c.link} onClick={(e) => { e.preventDefault(); void finish(c.link) }}>{tx(c.linkLabel) || t('Show me')}</a>}
              </li>
            ))}
          </ul>
          <div className="pu-toggle">
            <Switch checked={hidden} labelledBy="pu-toggle-words"
              onChange={(v) => { setHidden(v); saveWhatsNewHidden(v).catch(() => setHidden(!v)) }} />
            <span id="pu-toggle-words">{t("Don't show what's new after updates")}</span>
          </div>
          {finishErr && <p className="pu-fail" role="alert">{finishErr}</p>}
          <div className="sa-actions">
            <Button variant="primary" busy={finishing} onClick={() => void finish()}>{t('Done')}</Button>
            <button type="button" className="sa-text-btn" disabled={finishing} onClick={() => void finish()}>{t('Skip')}</button>
          </div>
        </>
      )}
    </StandaloneCard>
  )
}
