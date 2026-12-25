// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import { Dialog } from '../../ui/Overlay'
import { Chooser } from './Chooser'

/** What the globe opens. */
export default function Picker({ choose, close }: { choose: (code: string) => void; close: () => void }) {
  return (
    <Dialog title={t('Language')} onClose={close} size="wide" className="lang-dialog">
      <Chooser choose={choose} />
    </Dialog>
  )
}
