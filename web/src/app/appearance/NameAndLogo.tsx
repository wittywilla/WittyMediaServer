// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Settings, Name and logo (administrators): the server's name, its colors, the badge and the logo, on a page of its own.

import { t } from '../../i18n'
import { useDevice } from '../../sdui/useDevice'
import { LoadFailed, PageHead, Spinner } from '../ui/parts'
import { why } from '../words'
import { useLooks } from './data'
import { NameSection } from './NameSection'
import './appearance.css'

export function NameAndLogo() {
  const device = useDevice()
  const { value, failed, reload } = useLooks(device.formFactor)
  return (
    <>
      <PageHead title={t('Name and logo')} desc={t('Shown in the menu, on the sign-in page and in the browser tab, in every app. The license notice on the About page always stays.')} />
      {failed && !value ? <LoadFailed what={t('The name')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : <NameSection themes={value.themes} bare />}
    </>
  )
}
