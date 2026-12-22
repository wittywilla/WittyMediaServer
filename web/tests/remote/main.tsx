// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's own players, remote and /remote page, without the server's menu around them (its frame is WebAssembly built
// elsewhere). scripts/test-remote.mjs opens it in two tabs.
import { createRoot } from 'react-dom/client'
import { BrowserRouter, Link, Route, Routes } from 'react-router-dom'
import '../../src/app/shared/setup/setup.css'
import '../../src/styles.css'
import '../../src/design2.css'
import '../../src/finish.css'
import '../../src/ui/ui.css'
import '../../src/app/app.css'
import { PlayerHost } from '../../src/app/player/PlayerHost'
import PlayRoute from '../../src/app/player/PlayRoute'
import RemotePage from '../../src/app/remote/RemotePage'
import { RemoteProvider } from '../../src/app/remote/RemoteProvider'
import { SessionProvider } from '../../src/app/session'
import { installTVInput } from '../../src/tv'
import { ToastHost } from '../../src/ui/Toast'
import DiscRoute from '../../src/player/disc/DiscRoute'

installTVInput()
createRoot(document.getElementById('root')!).render(
  <SessionProvider waiting={(failed) => <p>{failed ? String(failed) : 'waiting'}</p>}>
    <BrowserRouter>
      <RemoteProvider>
        <PlayerHost>
          <main id="main">
            <Routes>
              <Route path="play/disc/:module/:item" element={<DiscRoute />} />
              <Route path="play/:item" element={<PlayRoute />} />
              <Route path="remote" element={<RemotePage />} />
              <Route path="*" element={<h1>Home <Link to="/remote">Devices</Link></h1>} />
            </Routes>
          </main>
        </PlayerHost>
      </RemoteProvider>
      <ToastHost />
    </BrowserRouter>
  </SessionProvider>,
)
