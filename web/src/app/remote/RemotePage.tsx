// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page at /remote: every other device, to steer or to take over from.
import { t } from '../../i18n'
import { PageHead } from '../ui/parts'
import { DeviceList } from './DeviceList'

export default function RemotePage() {
  return (
    <div className="ro-page">
      <PageHead title={t('Other devices')} desc={t('See what plays on your other devices, steer it, or move it here.')} />
      <DeviceList />
    </div>
  )
}
