// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The TV looks a person can choose, by the name each is kept under.

export const LOOKS = [['modern', 'Modern'], ['classic', 'Classic'], ['satellite', 'Satellite'], ['teletext', 'Teletext'], ['newspaper', 'Newspaper'], ['daytime', 'Daytime'], ['latenight', 'Late night'], ['bigpicture', 'Big picture'], ['outline', 'Outline'], ['custom', 'Custom']] as const

export const lookName = (id: string): string => LOOKS.find(([l]) => l === id)?.[1] ?? 'Modern'
