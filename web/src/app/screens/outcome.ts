// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// When a drawn page came out with nothing in it, so the app says what the server's sections don't. Pure.

type Node = { type: string; id?: string; state?: string; children?: Node[] }

const any = (n: Node, is: (n: Node) => boolean): boolean => is(n) || !!n.children?.some((c) => any(c, is))

/** Home with libraries but no featured title and no row besides the libraries themselves. */
export const emptyHome = (root: Node): boolean => !any(root, (n) => n.type === 'Hero' || n.type === 'Grid' || n.type === 'WidgetGrid' || (n.type === 'Shelf' && n.id !== 'libraries'))

/** A search that was made and found nothing: the server draws a row only for what it found. */
export const noResults = (root: Node, q: string | undefined): boolean => (q?.trim().length ?? 0) >= 2 && !any(root, (n) => n.type === 'Shelf' || n.type === 'Grid' || n.type === 'List')

/** A library's grid that has arrived with nothing in it. */
export const emptyLibrary = (root: Node): boolean => any(root, (n) => n.type === 'Grid' && !n.children?.length && n.state !== 'deferred' && n.state !== 'error' && n.state !== 'loading')
