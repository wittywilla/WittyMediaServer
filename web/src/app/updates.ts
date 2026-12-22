// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { UpdateRelease, UpdateStatus } from './api/client.generated'

/** The release to offer, for the banner and the page of updates alike: never the version that is running. */
export const newer = (status: UpdateStatus | null): UpdateRelease | undefined => (status?.latest && status.latest.version !== status.current ? status.latest : undefined)
