// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

import { t } from '../../../i18n'

/** The page that says which parts of their box modules may run without. */
export const PROTECTION = '/settings/module-protection'

/** What people call a part of the box. One this app doesn't know yet goes by the server's name for it. */
export const partName = (name: string): string => {
  switch (name) {
    case 'files': return t('Files')
    case 'network': return t('Network access')
    case 'ports': return t('Addresses it may reach')
    case 'programs': return t('Starting programs')
    case 'others': return t('Stopping other programs')
    case 'sockets': return t('Talking to other programs')
    case 'packets': return t('Incoming network traffic')
    default: return name
  }
}
