// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the owner may send someone who helps: how each thing stands, with every address, name and ID taken out.
import type { P2pOwnRelay, P2pStatus, P2pTestResult } from '../../api/client.generated'

const V4 = /\b\d{1,3}(?:\.\d{1,3}){3}\b/g
const V6 = /(?<![\w:])(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?![\w:])/gi
const ID = /\b(?:12D3Koo|Qm)[1-9A-HJ-NP-Za-km-z]{30,}\b/g
const CODE = /wittyrelay:[1-9A-HJ-NP-Za-km-z]+/g

export function hide(text: string, names: string[] = []): string {
  let out = text.replace(CODE, '(code)').replace(ID, '(id)').replace(V4, '(address)').replace(V6, '(address)')
  for (const n of names) if (n) out = out.split(n).join('(address)')
  return out
}

export function report(version: string, s: P2pStatus, relays: P2pOwnRelay[], test: P2pTestResult | null): string {
  const names = relays.flatMap((r) => r.places)
  const line = (state: string, title: string, detail: string) => `${state.padEnd(5)} ${title}: ${hide(detail, names)}`
  const node = s.node
  return [
    `WittyMediaServer ${version}, away from home`,
    s.verdict ? line(s.verdict.state, s.verdict.title, s.verdict.detail) : 'no verdict',
    ...(s.error ? [`error ${hide(s.error, names)}`] : []),
    '',
    ...s.steps.map((c) => line(c.state, c.title, c.detail)),
    '',
    ...(node ? [`reachable ${node.reachability}; router for UDP ${node.natUdp}, for TCP ${node.natTcp}; address book ${node.dhtPeers}; relays held ${node.relays}; connected ${node.connected}`] : ['not running']),
    ...relays.map((r, i) => line(r.state, r.public ? `relay ${i + 1} (public)` : `relay ${i + 1} (port ${r.port})`, r.error ?? r.allows ?? '')),
    ...(test ? ['', 'Tried from a second device:', ...test.steps.map((x) => line(x.state, x.name, x.detail))] : []),
  ].join('\n')
}
