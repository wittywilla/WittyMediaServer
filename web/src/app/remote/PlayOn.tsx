// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import { Dialog } from '../../ui/Overlay'
import { DeviceList } from './DeviceList'
import type { Handed } from './RemoteProvider'

export default function PlayOn({ handed, onClose }: { handed?: Handed; onClose: () => void }) {
  return (
    <Dialog title={handed ? t('Play on another device') : t('Other devices')} description={handed?.title} onClose={onClose}>
      <DeviceList handed={handed} onDone={onClose} />
    </Dialog>
  )
}
