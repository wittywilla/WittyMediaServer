// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Whose devices "Your devices" lists. The server tells an administrator everyone's; that page is about one's own.

/** The devices of one account. With no account named, none: nobody else's device may be signed out by mistake. */
export const ownSessions = <S extends { accountId: string }>(all: S[], accountId: string): S[] => (accountId ? all.filter((s) => s.accountId === accountId) : [])
