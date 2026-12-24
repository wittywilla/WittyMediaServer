// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type FormEvent } from 'react'
import { date, t, tn } from '../../../i18n'
import { IconPlus } from '../../../icons'
import { Button } from '../../../ui/Button'
import { Field, Input, Switch } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { addModuleStore, checkModuleStore, listModuleStores, previewModuleStore, removeModuleStore, setModuleStore, type ModuleStore, type ModuleStorePreview } from '../../api/client.generated'
import { useFormState, useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { attempt } from './data'
import { Back } from './ModulePage'
import { WaivedNow } from './WaivedBanner'

/** Where modules come from: the project's own store, and any an administrator added with its key. */
export function Stores() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listModuleStores(http))
  const [adding, setAdding] = useState(false)
  const [busy, setBusy] = useState('')
  const act = async (id: string, call: () => Promise<unknown>, done?: string) => { setBusy(id); await attempt(call, done); setBusy(''); reload() }
  const remove = async (s: ModuleStore) => {
    if (await ask({ title: t('Remove {name}?', { name: s.name }), body: t('Modules you installed from it stay, but get no more updates from it.'), confirm: t('Remove'), danger: true })) await act(s.id, () => removeModuleStore(http, s.id), t('{name} removed', { name: s.name }))
  }
  return (
    <>
      <Back />
      <WaivedNow />
      <PageHead title={t('Stores')} desc={t('Where modules come from. A module is a program that runs on this server, so only add a store from someone you trust.')}
        actions={<Button variant="primary" icon={<IconPlus />} onClick={() => setAdding(true)}>{t('Add a store')}</Button>} />
      {!value ? (failed ? <LoadFailed what={t('Stores')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <Section>
          {value.stores.map((s) => (
            <Row key={s.id} label={<><bdi>{s.name}</bdi>{s.official && <span className="set-pill live">{t('Official')}</span>}{s.private && <span className="set-pill">{t('Home network')}</span>}</>}
              desc={<><bdi>{s.url}</bdi><br />{t('Key: {key}', { key: s.fingerprint })}<br />{s.problem ? <span className="mod-why">{s.problem}</span> : s.checkedAt ? t('Last checked {time}', { time: date(s.checkedAt, { dateStyle: 'medium', timeStyle: 'short' }) }) : t('Not checked yet')}</>}>
              <Button size="sm" busy={busy === s.id} disabled={!s.enabled} aria-label={t('Check {name}', { name: s.name })} onClick={() => void act(s.id, () => checkModuleStore(http, s.id))}>{t('Check')}</Button>
              {!s.official && <Button size="sm" disabled={busy === s.id} aria-label={t('Remove {name}', { name: s.name })} onClick={() => void remove(s)}>{t('Remove')}</Button>}
              <Switch label={t('Use {name}', { name: s.name })} checked={s.enabled} disabled={busy === s.id} onChange={(enabled) => void act(s.id, () => setModuleStore(http, s.id, { enabled }))} />
            </Row>
          ))}
        </Section>
      )}
      {adding && <AddStore close={() => setAdding(false)} done={reload} />}
    </>
  )
}

function AddStore({ close, done }: { close: () => void; done: () => void }) {
  const { http } = useSession()
  const [url, setUrl] = useState('')
  const [name, setName] = useState('')
  const [home, setHome] = useState(false)
  const [trust, setTrust] = useState(false)
  const [found, setFound] = useState<ModuleStorePreview | null>(null)
  const { form, problems, failure, busy, check, send } = useFormState<'url' | 'name'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (!found) {
      if (check(url.trim() ? {} : { url: t('Type the store’s address.') })) void send(['url'], async () => { setFound(await previewModuleStore(http, { url: url.trim(), private: home })) })
    } else if (check(name.trim() ? {} : { name: t('Type a name for this store.') })) {
      void send(['name'], async () => { await addModuleStore(http, { name: name.trim(), url: url.trim(), key: found.key, private: home }); done(); close() })
    }
  }
  return (
    <Dialog title={t('Add a store')} onClose={close} description={found ? t('This is what is at that address. Compare the key with the one its makers show.') : t('Whoever runs a store can offer programs to run on this server.')}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
        {!found ? (
          <>
            <Field label={t('Address')} hint={t('It starts with https:// and ends with catalog.json.')} required error={problems.url}><Input type="url" value={url} onChange={(e) => setUrl(e.target.value)} maxLength={500} autoCapitalize="off" spellCheck={false} autoFocus /></Field>
            <Tick checked={home} onChange={setHome} title={t('It’s on my home network')} text={t('Only then may the server look for it there.')} />
          </>
        ) : (
          <>
            <Field label={t('Name')} required error={problems.name}><Input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} autoFocus /></Field>
            <p>{t('Key: {key}', { key: found.fingerprint })}</p>
            <p>{tn('It offers {count} module: {names}', 'It offers {count} modules: {names}', found.modules.length, { names: found.modules.slice(0, 12).join(', ') })}</p>
            <Tick checked={trust} onChange={setTrust} title={t('I trust whoever runs this store')} text={t('Nobody at this project has looked at what it offers.')} />
          </>
        )}
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy} disabled={!!found && !trust}>{found ? t('Add this store') : t('Look at it')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
