// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Settings, Appearance: the look, the theme, playing on this device, and (administrators) the server's name and logo.
// The settings menu links to #look, #theme, #player and #name. #required is what an administrator requires of whom.

import { useEffect, useRef, useState } from 'react'
import { useLocation } from 'react-router-dom'
import { t } from '../../i18n'
import { useDevice } from '../../sdui/useDevice'
import { useMe } from '../session'
import { LoadFailed, PageHead, Spinner } from '../ui/parts'
import { why } from '../words'
import { ColoursCard } from './ColoursCard'
import { useLooks } from './data'
import { LookSection } from './LookSection'
import { NameSection } from './NameSection'
import { PlayerSection } from './PlayerSection'
import { PolicyCard, RequiredCard } from './PolicyCard'
import { ThemeSection } from './ThemeSection'
import { paletteOf, type Scope } from './model.ts'
import './appearance.css'

export function Appearance() {
  const me = useMe()
  const device = useDevice()
  const { hash } = useLocation()
  const [scope, setScope] = useState<Scope>('device')
  const { value, failed, reload } = useLooks(device.formFactor)
  const admin = me.role === 'admin'
  // The part the address names, once it is drawn.
  const jumped = useRef('')
  const ready = !!value
  useEffect(() => {
    if (!ready || jumped.current === hash) return
    jumped.current = hash
    if (hash.length > 1) document.getElementById(hash.slice(1))?.scrollIntoView()
  }, [hash, ready])
  return (
    <>
      <PageHead title={t('Appearance')} desc={t('How the app looks.')} />
      {failed && !value ? <LoadFailed what={t('Appearance')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : (
        <>
          <LookSection looks={value.looks} themes={value.themes} themeId={value.theme.id} formFactor={device.formFactor} scope={scope} setScope={setScope} admin={admin} reload={reload} />
          <ThemeSection looks={value.looks} themes={value.themes} themeId={value.theme.id} formFactor={device.formFactor} scope={scope} setScope={setScope} role={me.role} reload={reload} />
          {admin && <RequiredCard looks={value.looks.looks} themes={value.themes} />}
          <ColoursCard modules={Object.keys(value.theme.modules ?? {})} palette={paletteOf(value.theme.tokens)} admin={admin} />
          <PlayerSection />
          {admin && <NameSection themes={value.themes} />}
          {admin && <PolicyCard looks={value.looks.looks} />}
        </>
      )}
    </>
  )
}
