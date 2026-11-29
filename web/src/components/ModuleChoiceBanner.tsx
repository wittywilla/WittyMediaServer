// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { useApp } from '../state'
import { Notice } from '../ui'
import { loadPostUpdate } from '../pages/setup/postUpdateApi'
import { t, tn } from '../i18n'

// A module that stopped fitting after post-update setup (a later withdrawal, an old version installed from a file)
// doesn't lock anyone out again: it is turned off, and administrators see this banner, which opens the same Modules
// step on its own at /setup/modules (docs/POST-UPDATE-SETUP.md). Nobody else sees it.

// Asked at most once a minute, however many pages draw the banner.
let last: { at: number; left: number } | null = null
let asking: Promise<number> | null = null
function needingChoice(): Promise<number> {
  if (last && Date.now() - last.at < 60_000) return Promise.resolve(last.left)
  asking ??= loadPostUpdate().then((v) => { last = { at: Date.now(), left: v.pending ? 0 : v.left }; return last.left }).finally(() => { asking = null })
  return asking
}

// forgetModuleChoices: the Modules step changed something, so the banner asks again.
export function forgetModuleChoices() { last = null }

export function ModuleChoiceBanner() {
  const { user, postUpdate } = useApp()
  const nav = useNavigate()
  const [left, setLeft] = useState(0)
  const admin = !!user?.isAdmin && !postUpdate
  useEffect(() => { if (admin) needingChoice().then(setLeft).catch(() => setLeft(0)) }, [admin])
  if (!admin || left === 0) return null
  return (
    <div className="upd-banner" data-module-choice-banner>
      <Notice tone="warn" title={tn('{count} module needs your choice', '{count} modules need your choice', left)} action={
        <div className="upd-banner-actions">
          <button type="button" className="btn primary sm" onClick={() => nav('/setup/modules')}>{t('Choose')}</button>
        </div>
      }>
        <span>{tn('It is turned off until you update or remove it. Everyone else can carry on using the server.', 'They are turned off until you update or remove them. Everyone else can carry on using the server.', left)}</span>
      </Notice>
    </div>
  )
}
