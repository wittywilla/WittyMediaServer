// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { IconPlus } from '../../icons'
import { Button } from '../../ui/Button'
import { Dialog, ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { deleteLibrary, listLibraries, startScan, updateLibrary, type Library } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { Folders, LibraryForm } from '../libraries'
import { kindName } from '../roles'
import { addLibrary, Scan } from '../scans'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { EmptyState } from '../../ui/EmptyState'
import { why } from '../words'

// The libraries: what each is called, what it holds, and the folders it comes from.
export function Libraries() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listLibraries(http))
  useChanges(['libraries'], reload)
  // The library being edited, or null for a new one; undefined for none.
  const [editing, setEditing] = useState<Library | null | undefined>(undefined)
  const libraries = value?.libraries

  const remove = async (library: Library) => {
    if (!await ask({ title: t('Remove {name}?', { name: library.name }), body: t('Its files stay where they are.'), confirm: t('Remove'), danger: true })) return
    try { await deleteLibrary(http, library.id); reload(); toast(t('{name} removed', { name: library.name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  return (
    <>
      <PageHead title={t('Libraries')} desc={t('What this server holds: each library has a name, a kind, and the folders on the server’s computer that it comes from.')}
        actions={<Button variant="primary" icon={<IconPlus />} onClick={() => setEditing(null)}>{t('Add a library')}</Button>} />
      {failed && !libraries ? <LoadFailed what={t('Your libraries')} why={why(failed)} retry={reload} />
        : !libraries ? <Spinner />
        : libraries.length === 0 ? <EmptyState title={t('No libraries yet')} text={t('Add one to tell the server where your media is.')} action={<Button onClick={() => setEditing(null)}>{t('Add your first library')}</Button>} />
        : (
          <Section>
            {libraries.map((l) => (
              <Row key={l.id} label={<><bdi>{l.name}</bdi> <span className="set-pill">{kindName(l.kind)}</span></>} desc={<Folders library={l} />}>
                <Scan library={l} />
                <Button size="sm" onClick={() => setEditing(l)} aria-label={t('Edit {name}', { name: l.name })}>{t('Edit')}</Button>
                <Button size="sm" onClick={() => void remove(l)} aria-label={t('Remove {name}', { name: l.name })}>{t('Remove')}</Button>
              </Row>
            ))}
          </Section>
        )}
      {editing !== undefined && (
        <Dialog title={editing ? t('Edit {name}', { name: editing.name }) : t('Add a library')} size="wide" className="set-modal" onClose={() => setEditing(undefined)}>
          <LibraryForm library={editing ?? undefined} onCancel={() => setEditing(undefined)}
            onSave={async (input) => {
              if (!editing) await addLibrary(http, input)
              else {
                const saved = await updateLibrary(http, editing.id, input)
                // Another folder is read at once; one taken away goes with the next scan too.
                if (String(saved.folders) !== String(editing.folders)) await startScan(http, saved.id, {}).catch((e) => toast(why(e), { tone: 'danger' }))
              }
              setEditing(undefined)
              reload()
            }} />
        </Dialog>
      )}
    </>
  )
}
