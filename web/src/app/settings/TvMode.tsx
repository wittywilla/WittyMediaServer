// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { backToTvMode, cameFromTvMode, forgetTvReturn, setTvMode, useTvMode } from '../../tvmode/mode'
import { PageHead, Row, Section } from '../ui/parts'

/** Settings, TV mode: this browser laid out and driven as a television is. Kept on this device only. */
export function TvModePage() {
  const on = useTvMode()
  return (
    <>
      <PageHead title={t('TV mode')} desc={t('For a big screen across the room: larger type, and everything reached with a remote, a game controller or the arrow keys.')} />
      <Section>
        <Row label={t('TV mode')} desc={t('Only on this device. Adding ?tv=1 to the address turns it on too, and ?tv=0 turns it off.')}>
          <Switch label={t('TV mode')} checked={on} onChange={(v) => { forgetTvReturn(); setTvMode(v) }} />
        </Row>
      </Section>
    </>
  )
}

/** After leaving TV mode to change something: the way back to it. */
export function BackToTv() {
  const on = useTvMode()
  const [gone, setGone] = useState(false)
  if (on || gone || !cameFromTvMode()) return null
  return (
    <div className="tv-return" role="note">
      <p>{t('You left TV mode to change something here.')}</p>
      <Button size="sm" variant="primary" onClick={backToTvMode}>{t('Back to TV mode')}</Button>
      <Button size="sm" onClick={() => { forgetTvReturn(); setGone(true) }}>{t('Stay here')}</Button>
    </div>
  )
}
