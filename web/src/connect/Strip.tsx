// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page's own mark over the app: which server this is, from its file, which the server can't draw over.
import { t } from '../i18n'
import type { Link } from './way'

// The server's ID as a few colours, so that two servers of one name don't look alike.
const colours = (id: string) => [-4, -3, -2, -1].map((i) => (id.charCodeAt(id.length + i) * 47) % 360)

export default function Strip({ link }: { link: Link }) {
  return (
    <div className="cn-strip" role="region" aria-label={t('Connection')}>
      <span className="cn-mark" aria-hidden="true">{colours(link.id).map((h, i) => <i key={i} data-h={h} ref={(el) => { el?.style.setProperty('--h', String(h)) }} />)}</span>
      <span className="cn-name">{link.name}</span>
      <button type="button" className="btn sm" aria-label={t('Disconnect')} title={t('Disconnect')} onClick={() => { link.leave(); window.location.assign('/') }}>
        <span className="cn-long">{t('Disconnect')}</span><span className="cn-short" aria-hidden="true">✕</span>
      </button>
    </div>
  )
}
