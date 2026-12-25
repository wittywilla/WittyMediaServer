// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The owner's own web services that are asked about titles. Each change is saved at once.
import { useRef, useState, type FormEvent } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Field, Input, Switch } from '../../../ui/Field'
import { Dialog, ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { LIMITS, listMetadataAgents, setMetadataAgents, testMetadataAgent, type MetadataAgent, type MetadataAgentFinding, type MetadataAgentInput, type MetadataAgentKind } from '../../api/client.generated'
import { useChanges } from '../../events'
import { focusInvalid, useReload, wrongField } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import './server.css'

const KINDS = (): { id: MetadataAgentKind; label: string }[] => [
  { id: 'movies', label: t('Movies') }, { id: 'discs', label: t('DVDs and Blu-rays') }, { id: 'videos', label: t('Home videos') }, { id: 'books', label: t('Books') },
]
const hostOf = (u: string) => { try { return new URL(u.replace(/\{[a-z]+\}/g, 'x')).host } catch { return u } }
// Left without a header, the server keeps the saved one.
const input = (a: MetadataAgent): MetadataAgentInput => ({ id: a.id, name: a.name, url: a.url, kinds: a.kinds, enabled: a.enabled })

export function MetadataAgents() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => listMetadataAgents(http))
  useChanges(['server'], reload)
  const [editing, setEditing] = useState<MetadataAgent | 'new' | null>(null)
  const [busy, setBusy] = useState(false)
  const agents = value?.agents
  const store = async (list: MetadataAgentInput[]) => {
    setBusy(true)
    try { set(await setMetadataAgents(http, { agents: list })) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const move = (i: number, by: number) => {
    const list = agents!.map(input)
    const [a] = list.splice(i, 1)
    list.splice(i + by, 0, a)
    void store(list)
  }
  const remove = async (a: MetadataAgent) => {
    if (await ask({ title: t('Remove the agent “{name}”?', { name: a.name }), confirm: t('Remove'), danger: true })) void store(agents!.filter((x) => x.id !== a.id).map(input))
  }
  return (
    <Section id="metadata-agents" title={t('Custom agents')} desc={t('Your own web services, for catalogues the built-in sources don’t cover. They are asked in this order and only fill in what is still empty. Changes here are saved at once.')}
      actions={<Button size="sm" variant="primary" disabled={!agents || agents.length >= LIMITS.MetadataAgentsInput.agents.maxItems} onClick={() => setEditing('new')}>{t('Add agent')}</Button>}>
      {!agents ? (failed ? <LoadFailed what={t('Custom agents')} why={why(failed)} retry={reload} /> : <Spinner />) : agents.length === 0 ? (
        <p className="srv-muted">{t('No custom agents yet. An agent is an address that answers with JSON, such as https://my-catalogue.local/lookup?title={title}&year={year}', { title: '{title}', year: '{year}' })}</p>
      ) : (
        <ol className="srv-rows">
          {agents.map((a, i) => (
            <li key={a.id} className="srv-row">
              <div className={a.enabled ? undefined : 'srv-off'}>
                <b>{a.name}</b>
                <span className="srv-muted">{[hostOf(a.url), a.kinds.map((k) => KINDS().find((x) => x.id === k)?.label ?? k).join(', '), a.headerName ? t('with a key') : ''].filter(Boolean).join(' · ')}</span>
              </div>
              <div className="srv-row-actions">
                <Button size="sm" variant="ghost" disabled={busy || i === 0} aria-label={t('Ask {name} earlier', { name: a.name })} onClick={() => move(i, -1)}>{t('Earlier')}</Button>
                <Button size="sm" variant="ghost" disabled={busy || i === agents.length - 1} aria-label={t('Ask {name} later', { name: a.name })} onClick={() => move(i, 1)}>{t('Later')}</Button>
                <Button size="sm" aria-label={t('Edit {name}', { name: a.name })} onClick={() => setEditing(a)}>{t('Edit')}</Button>
                <Button size="sm" variant="ghost" disabled={busy} aria-label={t('Remove {name}', { name: a.name })} onClick={() => void remove(a)}>{t('Remove')}</Button>
                <Switch label={t('{name} on', { name: a.name })} checked={a.enabled} disabled={busy} onChange={(v) => void store(agents.map((x) => (x.id === a.id ? { ...input(x), enabled: v } : input(x))))} />
              </div>
            </li>
          ))}
        </ol>
      )}
      {editing && agents && <AgentEditor agent={editing === 'new' ? null : editing} others={agents} onClose={() => setEditing(null)} onSaved={(list) => { set(list); setEditing(null) }} />}
    </Section>
  )
}

function AgentEditor({ agent, others, onClose, onSaved }: { agent: MetadataAgent | null; others: MetadataAgent[]; onClose: () => void; onSaved: (l: { agents: MetadataAgent[] }) => void }) {
  const { http } = useSession()
  const [id] = useState(() => agent?.id ?? 'agent-' + Math.random().toString(36).slice(2, 8))
  const [name, setName] = useState(agent?.name ?? '')
  const [url, setUrl] = useState(agent?.url ?? '')
  const [header, setHeader] = useState('')
  const [dropHeader, setDropHeader] = useState(false)
  const [kinds, setKinds] = useState<MetadataAgentKind[]>(agent?.kinds ?? ['movies'])
  const [title, setTitle] = useState('')
  const [year, setYear] = useState('')
  const [found, setFound] = useState<MetadataAgentFinding | null>(null)
  const [testFailed, setTestFailed] = useState('')
  const [problem, setProblem] = useState<{ url?: string; header?: string; name?: string }>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState('')
  const form = useRef<HTMLFormElement>(null)
  const valid = !!name.trim() && /^https?:\/\//.test(url.trim()) && kinds.length > 0
  const made = (): MetadataAgentInput => ({ id, name: name.trim(), url: url.trim(), kinds, enabled: agent?.enabled ?? true, ...(dropHeader ? { header: '' } : header.trim() ? { header: header.trim() } : {}) })
  const test = async () => {
    setBusy('test'); setFound(null); setTestFailed('')
    try { setFound(await testMetadataAgent(http, { agent: made(), title: title.trim(), year: year ? Number(year) : undefined, kind: kinds[0] })) } catch (e) { setTestFailed(why(e)) } finally { setBusy('') }
  }
  const save = async (e: FormEvent) => {
    e.preventDefault()
    if (!valid || busy) return
    setBusy('save'); setProblem({}); setFailure('')
    const mine = made()
    const list = others.some((x) => x.id === id) ? others.map((x) => (x.id === id ? mine : input(x))) : [...others.map(input), mine]
    try {
      onSaved(await setMetadataAgents(http, { agents: list }))
      toast(agent ? t('Agent saved') : t('Agent added'))
    } catch (err) {
      const field = wrongField(err) === 'agents' ? (err as { field?: string }).field?.split('/').pop() : undefined
      if (field === 'url' || field === 'header' || field === 'name') setProblem({ [field]: why(err) })
      else setFailure(why(err))
      setBusy('')
      focusInvalid(form.current)
    }
  }
  const L = LIMITS.MetadataAgentInput
  return (
    <Dialog title={agent ? t('Edit {name}', { name: agent.name }) : t('Add a custom agent')} onClose={onClose}>
      <form ref={form} className="ui-dialog-form srv-form" noValidate onSubmit={save}>
        <Field label={t('Name')} required error={problem.name}><Input value={name} maxLength={L.name.maxLength} onChange={(e) => setName(e.target.value)} autoFocus /></Field>
        <Field label={t('Address')} required error={problem.url} hint={t('Put {title}, {year} and {type} where those go.', { title: '{title}', year: '{year}', type: '{type}' })}>
          <Input className="srv-path" value={url} maxLength={L.url.maxLength} onChange={(e) => setUrl(e.target.value)} spellCheck={false} />
        </Field>
        <Field label={t('Key header (optional)')} error={problem.header} hint={agent?.headerName ? t('A {header} header is saved. Leave empty to keep it.', { header: agent.headerName }) : t('A header with its key, written as Name: value.')}>
          <Input type="password" className="srv-path" value={header} disabled={dropHeader} maxLength={L.header.maxLength} onChange={(e) => setHeader(e.target.value)} autoComplete="new-password" spellCheck={false} />
        </Field>
        {agent?.headerName && <label className="srv-check"><input type="checkbox" checked={dropHeader} onChange={(e) => setDropHeader(e.target.checked)} /><span>{t('Remove the saved key')}</span></label>}
        <fieldset className="srv-kinds">
          <legend>{t('Use it for')}</legend>
          {KINDS().map((k) => (
            <label key={k.id} className="srv-check"><input type="checkbox" checked={kinds.includes(k.id)} onChange={(e) => setKinds(e.target.checked ? [...kinds, k.id] : kinds.filter((x) => x !== k.id))} /><span>{k.label}</span></label>
          ))}
        </fieldset>
        <Field label={t('Try it with a title')}><Input value={title} maxLength={LIMITS.MetadataAgentTest.title.maxLength} onChange={(e) => setTitle(e.target.value)} /></Field>
        <Field label={t('Year')}><Input inputMode="numeric" value={year} onChange={(e) => setYear(e.target.value.replace(/\D/g, '').slice(0, 4))} /></Field>
        <div><Button size="sm" busy={busy === 'test'} disabled={!valid || !title.trim()} onClick={() => void test()}>{t('Look up')}</Button></div>
        {testFailed && <p className="set-note bad" role="alert">{testFailed}</p>}
        <div role="status">
          {found && (
            <>
              <b>{found.title}{found.year ? ` (${found.year})` : ''}</b>
              <span className="srv-muted">{[found.genres.slice(0, 3).join(', '), found.rating ? '★ ' + found.rating : '', found.picture ? t('Has a poster') : t('No poster')].filter(Boolean).join(' · ')}</span>
              {found.overview && <p>{found.overview.slice(0, 260)}{found.overview.length > 260 ? '…' : ''}</p>}
            </>
          )}
        </div>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" disabled={!valid} busy={busy === 'save'}>{agent ? t('Save agent') : t('Add agent')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
