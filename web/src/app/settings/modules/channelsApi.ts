// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The three channel routes, taken from the generated client. A client generated from a contract without them has none,
// and then the channel parts of the pages aren't there.

import * as client from '../../api/client.generated'
import type { Task } from '../../api/client.generated'
import type { Http } from '../../api/http'
import type { Channel, ModuleChannels } from './channelModel.ts'

type Changed = { channels: ModuleChannels; task?: Task }
type Routes = {
  getModuleChannels?: (http: Http) => Promise<ModuleChannels>
  setDefaultModuleChannel?: (http: Http, body: { default: Channel }) => Promise<Changed>
  setModuleChannel?: (http: Http, moduleId: string, body: { channel?: Channel }) => Promise<Changed>
}

export const channelRoutes = client as unknown as Routes
