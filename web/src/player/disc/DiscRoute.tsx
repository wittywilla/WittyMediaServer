// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page at play/disc/:module/:item: a disc played full screen through its module's routes. Item pages start a disc
// by going here, so the address can be opened again or shared.
import { useNavigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { useSession } from '../../app/session'
import DiscPlayer from './DiscPlayer'
import { moduleBase } from './reach'

export default function DiscRoute() {
  const { module = '', item = '' } = useParams()
  const { http } = useSession()
  const go = useNavigate()
  const back = () => { if (window.history.length > 1) go(-1); else go('/') }
  const base = moduleBase(module)
  if (!base || !item) {
    return (
      <div className="dp-msg" role="alert">
        <div className="box">{t('This isn’t a disc that can be played.')}<br />
          <button type="button" className="dp-btn" onClick={back}>{t('Back')}</button>
        </div>
      </div>
    )
  }
  return <DiscPlayer http={http} base={base} item={item} onClose={back} />
}
