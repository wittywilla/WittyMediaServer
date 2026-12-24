// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Every shared part in one place, in whatever theme is in use, for theme makers (/design, administrators). Nothing
// here is saved.

import { useState, type ReactNode } from 'react'
import { Navigate } from 'react-router-dom'
import { plain, t, tk, tx } from '../../i18n'
import { IconCheck, IconEdit, IconMore, IconPlay, IconPlus, IconTrash } from '../../icons'
import { Button, IconButton, LinkButton } from '../../ui/Button'
import { Chip, Chips, Segmented, Tabs } from '../../ui/Choice'
import { DataTable, type Column } from '../../ui/DataTable'
import { EmptyState } from '../../ui/EmptyState'
import { Field, Input, Select, Switch, Textarea } from '../../ui/Field'
import { Menu } from '../../ui/Menu'
import { Notice } from '../../ui/Notice'
import { ask, Dialog, Sheet } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { Tooltip } from '../../ui/Tooltip'
import { useMe, useSession } from '../session'
import { Bar, Brand, BrandMark, LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { SEEDS, WORKED } from './model.ts'
import { colourName } from './shared'
import './appearance.css'

const PARTS = [['colour', tk('Colour')], ['type', tk('Type')], ['buttons', tk('Buttons')], ['fields', tk('Fields')], ['choices', tk('Choices')], ['overlays', tk('Overlays')], ['messages', tk('Messages')], ['cards', tk('Cards')], ['states', tk('States')], ['progress', tk('Progress')], ['tables', tk('Tables')]]
const SIZES = ['2xs', 'xs', 'sm', 'md', 'base', 'lg', 'xl', '2xl', '3xl']
const cssVar = (k: string) => (k === 'accentHover' ? '--accent-2' : '--' + k.replace(/([a-z])([A-Z0-9])/g, '$1-$2').toLowerCase())

type Sample = { id: number; title: string; year: number }
const SAMPLES: Sample[] = [{ id: 1, title: 'The Lantern Keeper', year: 2019 }, { id: 2, title: 'North of Nowhere', year: 2004 }, { id: 3, title: 'A Quiet Harbour', year: 2023 }]

function Part({ id, children }: { id: string; children: ReactNode }) {
  return <Section id={id} title={tx(PARTS.find((p) => p[0] === id)![1])}>{children}</Section>
}

export function DesignPage() {
  const me = useMe()
  const { server } = useSession()
  const [on, setOn] = useState(true)
  const [seg, setSeg] = useState<'day' | 'week' | 'month'>('week')
  const [tab, setTab] = useState<'one' | 'two'>('one')
  const [chip, setChip] = useState(true)
  const [open, setOpen] = useState<'' | 'dialog' | 'sheet'>('')
  if (me.role !== 'admin') return <Navigate to="/" replace />
  const columns: Column<Sample>[] = [
    { key: 'title', header: t('Title'), cell: (r) => r.title, sort: (a, b) => a.title.localeCompare(b.title) },
    { key: 'year', header: t('Year'), cell: (r) => r.year, sort: (a, b) => a.year - b.year },
  ]
  return (
    <>
      <PageHead title={t('Design system')} desc={t('Every shared part, in the theme in use.')} actions={<LinkButton to="/settings/appearance#theme">{t('Themes')}</LinkButton>} />
      <nav className="ap-toc" aria-label={t('On this page')}>{PARTS.map(([id, name]) => <a key={id} href={'#' + id}>{tx(name)}</a>)}</nav>
      <Part id="colour">
        <ul className="ap-swatches">{[...SEEDS, ...WORKED].map((k) => <li key={k}><i style={{ background: `var(${cssVar(k)})` }} /><span>{colourName(k)}</span><code>{cssVar(k)}</code></li>)}</ul>
      </Part>
      <Part id="type">
        {SIZES.map((s) => <p key={s} style={{ fontSize: `var(--text-${s})`, margin: 0 }}>{t('Text size {size}', { size: s })}</p>)}
        <div className="brand"><BrandMark server={server} /><Brand server={server} /></div>
      </Part>
      <Part id="buttons">
        <div className="panel-actions">
          <Button variant="primary" icon={<IconPlay />}>{t('Primary')}</Button><Button icon={<IconPlus />}>{t('Default')}</Button><Button variant="ghost">{t('Ghost')}</Button>
          <Button variant="danger" icon={<IconTrash />}>{t('Danger')}</Button><Button disabled>{t('Disabled')}</Button><Button busy>{t('Busy')}</Button>
          <Button size="sm">{t('Small')}</Button><Button size="big">{t('Big')}</Button><IconButton label={t('Edit')}><IconEdit /></IconButton>
        </div>
      </Part>
      <Part id="fields">
        <Field label={t('Name')} hint={t('A hint under the field.')}><Input defaultValue={plain(t('Some text'))} /></Field>
        <Field label={t('With a problem')} error={t('This can’t be empty.')}><Input /></Field>
        <Field label={t('Pick one')}><Select options={[{ value: 'a', label: t('First') }, { value: 'b', label: t('Second') }]} /></Field>
        <Field label={t('Longer text')}><Textarea rows={3} /></Field>
      </Part>
      <Part id="choices">
        <Row label={t('Switch')}><Switch label={t('Switch')} checked={on} onChange={setOn} /></Row>
        <Tick checked={on} onChange={setOn} title={t('A choice that fills its row')} text={t('With a line about it.')} />
        <Segmented label={t('Period')} value={seg} onChange={setSeg} options={[{ value: 'day', label: t('Day') }, { value: 'week', label: t('Week') }, { value: 'month', label: t('Month') }]} />
        <Tabs label={t('Sections')} value={tab} onChange={setTab} items={[{ value: 'one', label: t('First') }, { value: 'two', label: t('Second') }]} />
        <Chips label={t('Filters')}><Chip selected={chip} onClick={() => setChip(!chip)} icon={chip ? <IconCheck /> : undefined}>{t('A filter')}</Chip></Chips>
      </Part>
      <Part id="overlays">
        <div className="panel-actions">
          <Button onClick={() => setOpen('dialog')}>{t('Dialog')}</Button>
          <Button onClick={() => setOpen('sheet')}>{t('Side sheet')}</Button>
          <Button onClick={() => void ask({ title: t('Are you sure?'), body: t('Nothing happens either way.'), danger: true })}>{t('Question')}</Button>
          <Menu label={t('More')} trigger={(p) => <button type="button" className="btn" {...p}><IconMore />{t('Menu')}</button>} items={[{ key: 'a', label: t('First') }, { kind: 'separator', key: 's' }, { key: 'b', label: t('Delete'), danger: true }]} />
          <Tooltip text={t('A short explanation')}><button type="button" className="btn">{t('Tooltip')}</button></Tooltip>
        </div>
        {open === 'dialog' && <Dialog title={t('Dialog')} onClose={() => setOpen('')} actions={<Button variant="primary" onClick={() => setOpen('')}>{t('Done')}</Button>}><p>{t('A dialog’s words.')}</p></Dialog>}
        {open === 'sheet' && <Sheet title={t('Side sheet')} onClose={() => setOpen('')}><p>{t('A sheet’s words.')}</p></Sheet>}
      </Part>
      <Part id="messages">
        <Notice>{t('Something to know.')}</Notice><Notice tone="ok">{t('Something went well.')}</Notice><Notice tone="warn">{t('Something needs a look.')}</Notice><Notice tone="danger">{t('Something went wrong')}</Notice>
        <div className="panel-actions">{(['neutral', 'ok', 'warn', 'danger'] as const).map((tone, i) => <Button key={tone} onClick={() => toast([t('A message'), t('Saved'), t('Check this'), t('Something went wrong')][i], { tone })}>{[t('Plain toast'), t('Success toast'), t('Warning toast'), t('Error toast')][i]}</Button>)}</div>
      </Part>
      <Part id="cards">
        <div className="ap-cards">{SAMPLES.map((s) => <article key={s.id}><h3>{s.title}</h3><p className="muted">{s.year}</p></article>)}</div>
      </Part>
      <Part id="states">
        <Spinner /><EmptyState title={t('Nothing here yet')} text={t('What to do about it.')} /><LoadFailed what={t('This list')} why={t('Can’t reach your server.')} />
      </Part>
      <Part id="progress">
        <Bar value={40} label={t('Copying')} /><Bar label={t('Working')} />
      </Part>
      <Part id="tables">
        <DataTable columns={columns} rows={SAMPLES} rowKey={(r) => r.id} caption={t('Sample titles')} />
      </Part>
    </>
  )
}
