// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page of a module for someone who only has choices of their own there.
import { useContext } from 'react'
import { NotFound, PageHead, Spinner } from '../ui/parts'
import { ModuleChoices } from './modules/ModuleSettings'
import { ModuleIcon } from './modules/parts'
import { ModulesContext } from './ModulesContext'

/** /settings/modules/<id> without the manager's part. */
export function OwnModulePage({ id }: { id: string }) {
  const here = useContext(ModulesContext)
  if (!here) return <Spinner />
  const module = here.find((m) => m.id === id)
  if (!module) return <NotFound />
  return (
    <>
      <div className="mod-head">
        <ModuleIcon item={{ id: module.id, name: module.name, here: module }} big />
        <PageHead title={module.name} desc={module.summary} />
      </div>
      <ModuleChoices id={id} />
    </>
  )
}
