// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeSettings, deleteLibrary, getSettings, listLibraries, type Library, type SettingsChange } from '../api/client.generated'
import { useReload } from '../forms'
import { Folders, LibraryForm } from '../libraries'
import { kindName } from '../roles'
import { addLibrary } from '../scans'
import { useSession } from '../session'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'

/** The libraries, and how what is found is kept. */
export function MediaStep({ head, actions, advanced }: StepProps & { advanced: boolean }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listLibraries(http))
  const settings = useReload(() => getSettings(http))
  const [adding, setAdding] = useState(false)
  const libraries = value?.libraries

  const remove = async (library: Library) => {
    if (!await ask({ title: t('Remove {name}?', { name: library.name }), body: t('Its files stay where they are.'), confirm: t('Remove'), danger: true })) return
    try { await deleteLibrary(http, library.id); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const save = async (change: SettingsChange) => {
    try { settings.set(await changeSettings(http, change)) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <section className="su-narrow">
      {head}
      {failed ? <LoadFailed what={t('Your libraries')} why={why(failed)} retry={reload} />
        : !libraries ? <Spinner />
        : (
          <>
            {libraries.length > 0 && (
              <>
                <ul className="app-setup-libs su-two" aria-label={t('Libraries')}>
                  {libraries.map((l) => (
                    <li key={l.id}>
                      <div><b>{l.name}</b> {l.name !== kindName(l.kind) && <span className="muted">{kindName(l.kind)}</span>}<Folders library={l} /></div>
                      <Button size="sm" onClick={() => void remove(l)} aria-label={t('Remove {name}', { name: l.name })}>{t('Remove')}</Button>
                    </li>
                  ))}
                </ul>
                <p className="muted" role="status">{t('Scanning has started. It goes on while you finish.')}</p>
              </>
            )}
            {adding || libraries.length === 0
              ? <LibraryForm onCancel={libraries.length ? () => setAdding(false) : undefined} onSave={async (input) => { await addLibrary(http, input); setAdding(false); reload() }} />
              : <Button onClick={() => setAdding(true)}>{t('Add a library')}</Button>}
          </>
        )}
      {settings.value && (
        <Section>
          <Row label={t('Save posters and details beside your media')} desc={t('So they stay with the files if you move them.')}>
            <Switch label={t('Save posters and details beside your media')} checked={settings.value.saveMetadata} onChange={(saveMetadata) => void save({ saveMetadata })} />
          </Row>
          {(advanced || !!libraries?.length) && <Row label={t('Adding a folder of a kind you have')}>
            <Select aria-label={t('Adding a folder of a kind you have')} value={typeof settings.value.values.libraryGrouping === 'string' ? settings.value.values.libraryGrouping : 'combine'} onChange={(e) => void save({ values: { libraryGrouping: e.target.value } })}
              options={[{ value: 'combine', label: t('It joins that library') }, { value: 'separate', label: t('It becomes a library of its own') }]} />
          </Row>}
        </Section>
      )}
      {actions}
    </section>
  )
}
