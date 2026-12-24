// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How a video's subtitles can look, in words: for the player's own choices and for Settings. Drawn in player.css.
import { t } from '../../i18n'
import type { ViewPrefs } from '../../player/viewPrefs'

export const SUBTITLE_SIZES = (): [number, string][] => [[0.8, t('Small')], [1, t('Medium')], [1.25, t('Large')], [1.5, t('Very large')]]
export const SUBTITLE_STYLES = (): [ViewPrefs['subtitleStyle'], string][] => [['shaded', t('Shaded')], ['box', t('Black box')], ['outline', t('Outline')], ['yellow', t('Yellow on black')]]
