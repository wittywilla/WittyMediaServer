// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The buttons modules add to one title or library, beside what the server drew. With none, nothing is shown.

import { t } from '../../i18n'
import { IconPlug } from '../../icons'
import { Button } from '../../ui/Button'
import { Menu } from '../../ui/Menu'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { actionsFor, type Subject } from './actionModel.ts'
import { readModuleActions } from './moduleMenus'
import { useModuleRun } from './moduleRun'
import { useModuleKind } from './useModuleKind'

export function ModuleActions({ about }: { about: Subject }) {
  const { http } = useSession()
  const me = useMe()
  const all = useReload(() => readModuleActions(http))
  useChanges(['module'], all.reload)
  const { run, busy, dialog } = useModuleRun(t('A module'))
  const actions = actionsFor(all.value ?? [], useModuleKind(http, about, all.value ?? []), me.role)
  if (!actions.length) return null
  return (
    <>
      <Menu label={t('From modules')} items={actions.map((a) => ({ key: a.module + '.' + a.id, label: a.label, onSelect: () => void run(a, about.on === 'item' ? { item: about.id } : { library: about.id }) }))}
        trigger={(p) => <Button {...p} size="sm" busy={busy} icon={<IconPlug />}>{t('From modules')}</Button>} />
      {dialog}
    </>
  )
}
