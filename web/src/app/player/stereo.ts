// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// 3D in the app's player: the key a video's own viewing choices are kept under, and where its picture is drawn, so the
// canvas that shows one eye (or both, for coloured glasses) lies over it.
import { useState } from 'react'
import { discKey } from '../../player/disc/view'

export type Rect = { left: number; top: number; width: number; height: number }

/** A title's number, as the choices are kept (the disc player's rule; anything else is told apart from titles). */
export const useViewKey = (id: string): number => useState(() => discKey('video', id))[0]

/** The part of the element the picture fills, as object-fit: contain puts it. Null until its size is known. */
export function pictureRect(v: Pick<HTMLVideoElement, 'videoWidth' | 'videoHeight' | 'clientWidth' | 'clientHeight' | 'offsetLeft' | 'offsetTop'>): Rect | null {
  if (!v.videoWidth || !v.videoHeight) return null
  const scale = Math.min(v.clientWidth / v.videoWidth, v.clientHeight / v.videoHeight)
  const width = v.videoWidth * scale, height = v.videoHeight * scale
  return { left: v.offsetLeft + (v.clientWidth - width) / 2, top: v.offsetTop + (v.clientHeight - height) / 2, width, height }
}
