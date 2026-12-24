// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The server names a wide picture for the largest screen a page may be drawn on. This asks for no more of it than this
// window shows, so a spotlight doesn't cost a weak computer a 4K picture.

/** The widths the server keeps (wms-pictures, widths.rs). */
const WIDTHS = [320, 480, 640, 1280, 1920, 2560, 3840]

/** `url` with its `w=` made smaller, never larger, for a picture that covers a box of this size. */
export function fitted(url: string, box: { width: number; height: number; ratio: number }, aspect = 16 / 9): string {
  const sent = Number(/[?&]w=(\d+)/.exec(url)?.[1] || 0)
  // A tall box shows the middle of a wide picture, which is then as tall as the box.
  const need = Math.max(box.width, box.height * aspect) * (box.ratio || 1)
  const width = WIDTHS.find((w) => w >= need)
  return sent && need > 0 && width && width < sent ? url.replace(/([?&]w=)\d+/, `$1${width}`) : url
}
