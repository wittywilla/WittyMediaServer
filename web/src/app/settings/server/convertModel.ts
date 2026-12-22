// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The rules of library transcoding, with nothing drawn.
import type { ConversionLibrary, ConversionRule } from '../../api/client.generated'

export const ruleOf = (l: ConversionLibrary): ConversionRule => ({ policy: l.policy, output: l.output, allowWrites: l.allowWrites, readOnly: l.readOnly, auto: l.auto })

export const ruleChanged = (a: ConversionRule, l: ConversionLibrary) => JSON.stringify(a) !== JSON.stringify(ruleOf(l))

/** Why a real conversion can't be started, or '' when it can. It does what is saved, so unsaved changes hold it back. */
export function cantStart(enabled: boolean, l: ConversionLibrary, dirty: boolean, going: boolean): '' | 'off' | 'blocked' | 'going' | 'dirty' | 'unsaved' {
  if (!enabled) return 'off'
  if (l.blocked || l.readOnly) return 'blocked'
  if (going) return 'going'
  if (dirty) return 'dirty'
  return l.saved ? '' : 'unsaved'
}
