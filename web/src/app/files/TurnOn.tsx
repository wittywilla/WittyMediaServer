// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The button that turns an installed module on, asking first for what nobody agreed to yet. In a file of its own so that
// pages which only look through folders don't carry the module pages with them.

import { useModules } from '../settings/modules/data'
import { OnOff } from '../settings/modules/Start'

export default function TurnOn({ id }: { id: string }) {
  const modules = useModules()
  const m = modules.list?.find((x) => x.id === id)?.here
  return m && !m.enabled ? <OnOff m={m} modules={modules} button /> : null
}
