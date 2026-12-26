// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { cloneElement, isValidElement, useId, type CSSProperties, type ReactElement, type ReactNode, useEffect, useState } from 'react'
import { LanguageGlobe } from '../language/corner'
import { brandParts, DEFAULT_NAME } from '../../brandName'
import { legibleParts, markStyle, type BrandColor, type StyledPart } from '../../brandStyle.ts'
import { BrandText } from '../../components/BrandText'
import { t } from '../../i18n'
import { IconCheck, IconInfo } from '../../icons'
import { useThemeJson } from '../../sdui/frame/useThemeJson'
import { LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Input, Select, Textarea } from '../../ui/Field'
import type { NamePart, ServerInfo } from '../api/client.generated'
import { useTitle } from './a11y'

// Small versions of what the old app draws with its own state (common.tsx, StandaloneCard, settings/ui.tsx): the same
// markup and classes, so the same CSS draws them, with nothing from the old API behind them.

/** What the server says about its name: enough to draw it, and its badge. */
export type NameShown = Pick<ServerInfo, 'name' | 'nameParts' | 'mark'>

// The server sends its name in parts, each with its colour, so every app draws it alike. A kind this app doesn't know
// yet is drawn in the plain text colour.
export const styled = (parts: NamePart[]): StyledPart[] => parts.map((p) => ({ text: p.text, color: p.color as BrandColor, bold: p.bold }))

/** The square badge beside the name: the owner's picture or the app's, or letters in the name's colours. */
export function BrandMark({ server }: { server?: NameShown }) {
  if (!server || server.mark.kind === 'image' || !server.mark.shown) return <img className="brand-mark" src={server?.mark.picture ?? '/icon.svg'} alt="" />
  return <span className={'brand-mark brand-badge' + (Array.from(server.mark.shown ?? '').length > 2 ? ' long' : '')} aria-hidden="true" style={markStyle(styled(server.nameParts)) as CSSProperties}>{server.mark.shown}</span>
}

/** The server's name in its colours, readable on this theme; `asChosen`, exactly the colours chosen, in a preview that
 * says which are too faint. Before the server has said, every other word is in the theme's colour. */
export function Brand({ server, name = server?.name ?? '', asChosen }: { server?: NameShown; name?: string; asChosen?: boolean }) {
  const shown = name || DEFAULT_NAME
  const theme = useThemeJson(true)
  const { bg = '', bg2 = '' } = asChosen ? {} : (JSON.parse(theme || '{}').colors || {})
  const parts = server?.nameParts.length ? legibleParts(styled(server.nameParts), [bg, bg2]) : brandParts(shown, 'auto')
  return <BrandText name={shown} parts={parts} title={shown} />
}

/** A page of its own, with no app around it: one card, centred, with the server's mark and name at the top. */
export function StandaloneCard({ children, server, wide, label, className, foot }: { children: ReactNode; server?: NameShown; wide?: boolean; label?: string; className?: string; foot?: ReactNode }) {
  return (
    <main className="sa-page" id="main" tabIndex={-1}>
      <LanguageGlobe />
      <section className={'sa-card' + (wide ? ' wide' : '') + (className ? ' ' + className : '')} data-standalone-card aria-label={label}>
        <div className="sa-brand"><BrandMark server={server} /><Brand server={server} /></div>
        {children}
        {foot && <div className="sa-foot">{foot}</div>}
      </section>
    </main>
  )
}

export function Spinner() {
  // Words put into a status after a moment are read; a name on an empty one often isn't.
  const [late, setLate] = useState(false)
  useEffect(() => { const timer = window.setTimeout(() => setLate(true), 1000); return () => window.clearTimeout(timer) }, [])
  return <div className="loading-box" role="status">{late && <span className="sr-only">{t('Loading')}</span>}<div className="spinner" /></div>
}


/** A page that couldn't be read. It is announced, and the person may try again. */
export function LoadFailed({ what, why, retry, children }: { what: string; why: string; retry?: () => void; children?: ReactNode }) {
  return (
    <div className="empty" role="alert">
      <span className="empty-ic" aria-hidden="true"><IconInfo /></span>
      <h2 className="empty-title">{t('{what} couldn’t be loaded', { what })}</h2>
      <p>{why}</p>
      {retry && <button type="button" className="btn" onClick={retry}>{t('Try again')}</button>}
      {children}
    </div>
  )
}

// ---------------------------------------------------------------- Settings' parts

export function PageHead({ title, desc, actions }: { title: string; desc?: ReactNode; actions?: ReactNode }) {
  useTitle(title)
  return (
    <header className="set-head">
      <div><h1>{title}</h1>{desc && <p>{desc}</p>}</div>
      {actions && <div className="set-head-actions">{actions}</div>}
    </header>
  )
}

export function Section({ title, desc, actions, children, id }: { title?: string; desc?: ReactNode; actions?: ReactNode; children: ReactNode; id?: string }) {
  const heading = useId()
  return (
    <section className="set-card" id={id} aria-labelledby={title ? heading : undefined}>
      {(title || desc || actions) && <header className="set-card-head">
        <div>{title && <h2 id={heading}>{title}</h2>}{desc && <p>{desc}</p>}</div>
        {actions && <div className="set-card-actions">{actions}</div>}
      </header>}
      <div className="set-card-body">{children}</div>
    </section>
  )
}

// A control that is a field on its own is named and described by the row's words; anything else is a group they name.
const LONE_FIELDS = new Set<unknown>(['select', 'input', 'textarea', Select, Input, Textarea])

export function Row({ label, desc, children, stack }: { label: ReactNode; desc?: ReactNode; children?: ReactNode; stack?: boolean }) {
  const id = useId()
  const labelId = id + 'l', descId = desc ? id + 'd' : undefined
  let control = children
  let group = true
  if (isValidElement(children) && LONE_FIELDS.has(children.type)) {
    const el = children as ReactElement<Record<string, unknown>>
    if (!el.props['aria-label'] && !el.props['aria-labelledby']) control = cloneElement(el, { 'aria-labelledby': labelId, 'aria-describedby': descId })
    group = false
  }
  return (
    <div className={'set-row' + (stack ? ' stack' : '')}>
      <div className="set-row-text">
        <div className="set-row-label" id={labelId}>{label}</div>
        {desc && <div className="set-row-desc" id={descId}>{desc}</div>}
      </div>
      {children !== undefined && (group
        ? <div className="set-row-ctl" role="group" aria-labelledby={labelId} aria-describedby={descId}>{control}</div>
        : <div className="set-row-ctl">{control}</div>)}
    </div>
  )
}

/** Appears only while something has changed. */
export function SaveBar({ dirty, busy, save, discard }: { dirty: boolean; busy: boolean; save: () => void; discard: () => void }) {
  if (!dirty) return null
  return (
    <div className="set-savebar" role="region" aria-label={t('Unsaved changes')}>
      <span><i className="set-dot" />{t('You have unsaved changes')}</span>
      <button type="button" className="btn ghost sm" onClick={discard} disabled={busy}>{t('Discard')}</button>
      <button type="button" className="btn primary sm" onClick={save} disabled={busy}>{busy ? t('Saving…') : t('Save changes')}</button>
    </div>
  )
}

/** A yes or no that is saved with the form: a whole row that can be pressed, as in the old app's setup. */
export function Tick({ checked, onChange, title, text }: { checked: boolean; onChange: (v: boolean) => void; title: ReactNode; text?: string }) {
  return (
    <button type="button" role="checkbox" aria-checked={checked} className={'su-tick plain' + (checked ? ' on' : '')} onClick={() => onChange(!checked)}>
      <span className="su-tick-box" aria-hidden="true">{checked && <IconCheck size={16} />}</span>
      <span className="su-tick-words"><b>{title}</b>{text && <span className="su-tick-text">{text}</span>}</span>
    </button>
  )
}

/** How far something is, as the old app's progress bar draws it. */
export function Bar({ value, label }: { value?: number; label: string }) {
  return (
    <div className={'ui-progress' + (value === undefined ? ' busy' : '')}>
      <div className="ui-progress-track" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={value === undefined ? undefined : 100} aria-valuenow={value}>
        <i style={value === undefined ? undefined : { transform: `scaleX(${Math.max(0, Math.min(100, value)) / 100})` }} />
      </div>
    </div>
  )
}

/** An address with nothing at it, drawn inside the frame. */
export function NotFound() {
  return <><h1 className="sr-only">{t('Page not found')}</h1><EmptyState title={t('There’s no page here')} text={t('The address may have changed, or it may be mistyped.')} action={<><LinkButton variant="primary" to="/">{t('Go to Home')}</LinkButton> <LanguageGlobe inline /></>} /></>
}
