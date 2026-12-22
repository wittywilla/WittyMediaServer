// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A text to copy by hand, selected, where the browser won't let the app reach the clipboard (admin-screens.md, copy).

import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Textarea } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'

const mac = () => /mac|iphone|ipad/i.test(navigator.platform)

export function CopyByHand({ text, onClose }: { text: string; onClose: () => void }) {
  return (
    <Dialog size="sm" title={t('Copy this')} onClose={onClose} actions={<Button variant="primary" onClick={onClose}>{t('Done')}</Button>}>
      <Field label={mac() ? t('Press Cmd+C') : t('Press Ctrl+C')}>
        <Textarea readOnly autoFocus rows={3} value={text} onFocus={(e) => e.currentTarget.select()} />
      </Field>
    </Dialog>
  )
}
