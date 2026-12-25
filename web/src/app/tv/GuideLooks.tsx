// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Choosing the look beside the live guide: the same small pictures as over a channel. Moving over one shows the guide
// in it at once; choosing keeps it; Back puts things as they were. An administrator may give everyone the same one.

import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { getModuleSettings, saveModuleSettings, setModuleStep } from '../api/client.generated'
import { why } from '../words'
import { useSession } from '../session'
import { keepTvLook } from '../tvLook'
import { LOOKS, lookName } from './looks'
import '../player/cable/cable-looks.css'
import './guide-looks-panel.css'

export function GuideLooks({ module, current, onTry, onClose }: { module: string; current: string; onTry: (look: string | null) => void; onClose: (kept: string | null) => void }) {
  const { http, me } = useSession()
  const box = useRef<HTMLDialogElement>(null)
  const [on, setOn] = useState(current || 'modern')
  const [everyone, setEveryone] = useState<string | null>(null)
  const admin = me?.role === 'admin'
  // Left any other way (a remote's Back goes back a page), what was tried is put away.
  const kept = useRef(false)
  const drop = useRef(onTry)
  useEffect(() => {
    const el = box.current
    if (el && !el.open) el.showModal()
    el?.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus()
    return () => { el?.close(); if (!kept.current) drop.current(null) }
  }, [])
  useEffect(() => {
    if (!admin) return
    getModuleSettings(http, module, { scope: 'server' }).then((s) => setEveryone(String((s.values as Record<string, unknown> | undefined)?.tvTheme ?? '')), () => {})
  }, [http, module, admin])
  const fail = (e: unknown) => toast(why(e), { tone: 'danger' })
  const keep = (id: string) => {
    kept.current = true
    keepTvLook(id)
    saveModuleSettings(http, module, { values: { guideTheme: id } }, { scope: 'person' }).then(() => onClose(id), fail)
  }
  const forAll = () => {
    saveModuleSettings(http, module, { values: { tvTheme: on } }, { scope: 'server' }).then(() => {
      setEveryone(on)
      toast(t('Everyone starts with the {name} look', { name: t(lookName(on)) }))
      // The setup step that asks this is answered; a server without it says 404, which is as good.
      setModuleStep(http, module, 'look', { state: 'done' }).catch(() => {})
    }, fail)
  }
  const move = (e: KeyboardEvent) => {
    // A remote's Back closes this, and not the page under it.
    if (['Escape', 'GoBack', 'BrowserBack'].includes(e.key) || e.keyCode === 461 || e.keyCode === 10009) { e.preventDefault(); e.stopPropagation(); onClose(null); return }
    // Two columns beside the guide; on a phone the looks are one row.
    const down = window.matchMedia?.('(max-width: 700px)').matches ? 1 : 2
    const by = ({ ArrowUp: -down, ArrowDown: down, ArrowLeft: -1, ArrowRight: 1 } as Record<string, number>)[e.key]
    if (!by) return
    const all = [...box.current!.querySelectorAll<HTMLElement>('button')]
    const at = all.indexOf(document.activeElement as HTMLElement)
    const next = all[Math.max(0, Math.min(all.length - 1, at + (document.dir === 'rtl' && (e.key === 'ArrowLeft' || e.key === 'ArrowRight') ? -by : by)))]
    e.preventDefault(); e.stopPropagation(); next?.focus()
  }
  return (
    <dialog ref={box} role="dialog" className="tvl" aria-label={t('Look')} onKeyDown={move} onCancel={(e) => { e.preventDefault(); onClose(null) }}>
      <h2>{t('Look')}</h2>
      <div className="tvl-grid">
        {LOOKS.map(([id, name]) => <button key={id} type="button" className="tvl-item" aria-pressed={id === (current || 'modern')}
          onFocus={() => { setOn(id); onTry(id) }} onPointerEnter={() => { setOn(id); onTry(id) }} onClick={() => keep(id)}>
          <span className="cb-swatch" data-look={id} aria-hidden="true"><i /><i /><i /></span><span>{t(name)}</span>
        </button>)}
      </div>
      {admin && everyone !== null && <p className="tvl-all">
        <span>{t('Everyone starts with {name}.', { name: t(lookName(everyone)) })}</span>
        {(everyone || 'modern') !== on && <button type="button" className="btn sm" onClick={forAll}>{t('Give everyone {name}', { name: t(lookName(on)) })}</button>}
      </p>}
      <button type="button" className="btn" onClick={() => onClose(null)}>{t('Back')}</button>
    </dialog>
  )
}
