// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One server, reached from this page: WittyRelay's browser half (docs/BROWSER.md there). The connection, the sign-in it
// carries, and joining again when it is gone.
import init, { Way, enrol, read_file, read_link, type Answer } from '@wittywilla/wittyrelay-browser'
import { keep, type Face, type Kept } from './keep'

export type Contents = {
  kind?: 'invite' | 'relay'
  server: { id: string; name: string; color?: string; picture?: string }
  addrs: string[]
  /** `until`: Unix seconds. A link says nothing but its secret. */
  invite?: { secret: string; until?: number; asks?: boolean; profile?: string; administrator?: boolean }
  from?: string
  protected?: boolean
}
export type Read = { contents?: Contents; locked?: boolean; bad?: string }
/** `used`, `expired`, `wrong` and `refused` are the server's answers to an invitation. `noway`: a relay for everybody introduced the two, and no straight way exists between them. */
export class Unreached extends Error { constructor(readonly why: 'noway' | 'unreachable' | 'refused' | 'used' | 'expired' | 'wrong', detail = '') { super(detail) } }

let ready: Promise<unknown> | undefined
const wasm = () => (ready ??= init())

export async function readFile(bytes: Uint8Array, password?: string): Promise<Read> {
  await wasm()
  return JSON.parse(read_file(bytes, password)) as Read
}

// A page out of sight this long may have lost its connection without hearing of it; and how long it then has to answer.
const AWAY_MS = 5000
// How often an invitation is shown again while somebody at the server still has to say yes, and how many times in a row
// the server may not be reached meanwhile.
const AGAIN_MS = 3000
const LOST = 6
const ANSWER_MS = 4000
// How long a straight way is waited for while a relay already works.
const MEET_MS = 2000

/** An invitation link: from the page's own address, a QR code, or pasted. */
export async function readLink(text: string): Promise<Read> {
  await wasm()
  return JSON.parse(read_link(text)) as Read
}
export const isLink = (text: string) => /^\s*wittymedia:\/\/p2p\/|#p2p\//.test(text)

type Enrolled = { ok: boolean; reason?: string; number?: string; code?: string }
const NO = ['used', 'expired', 'wrong'] as const

/** Shows the invitation, and shows it again for as long as somebody has to say yes. `waits` gets the number to read out. */
async function letIn(c: Contents, device: string, seed: Uint8Array, waits: (number: string) => void, off: AbortSignal): Promise<string> {
  for (let lost = 0; ;) {
    let answer: Enrolled | undefined
    try { answer = JSON.parse(await enrol(c.server.id, c.addrs, c.invite!.secret, device, seed)) as Enrolled } catch (e) {
      // Before the first answer there is nothing to wait for.
      if (!lost++ || lost > LOST) throw new Unreached('unreachable', String(e))
    }
    if (off.aborted) throw off.reason
    if (answer?.ok && answer.code) return answer.code
    if (answer && answer.reason !== 'waiting') throw new Unreached(NO.find((x) => x === answer.reason) ?? 'refused', answer.reason)
    if (answer) { lost = 1; waits(answer.number ?? '') }
    await new Promise((done) => setTimeout(done, AGAIN_MS * Math.max(1, lost)))
    if (off.aborted) throw off.reason
  }
}

export class Link {
  private way: Way
  private joining: Promise<void> | undefined
  /** Set once "Remember this device" holds: every new sign-in is kept too. */
  remember = false
  token = ''

  private constructor(readonly id: string, readonly face: Face, private addrs: string[], private seed: Uint8Array) {
    this.way = new Way(seed)
    let since = 0
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) since = Date.now()
      else if (since && Date.now() - since > AWAY_MS) this.back()
    })
  }

  /**
   * Seen again. Phones stop a page nobody looks at, and its connection ends on the other side while this one still
   * believes in it: whatever was asked would wait for nothing. So it is tried first, and made again when it is silent.
   */
  private back() {
    if (this.joining || !this.way.way(this.id)) return
    this.joining = (async () => {
      const there = await Promise.race([
        this.way.whereabouts(this.id).then(() => true, () => false),
        new Promise<boolean>((done) => setTimeout(done, ANSWER_MS, false)),
      ])
      if (there) return
      this.way.leave(this.id)
      await this.reach()
    })().finally(() => { this.joining = undefined })
    // Whoever asks next hears of it, or tries again.
    this.joining.catch(() => undefined)
  }

  get name() { return this.face.called || this.face.name }

  /** A new device, from an invitation: is let in, connects, and signs in with the code the server gives. */
  static async enrolled(c: Contents, device: string, waits: (number: string) => void, off: AbortSignal): Promise<Link> {
    await wasm()
    if (!c.invite) throw new Unreached('refused', 'no invitation')
    const seed = crypto.getRandomValues(new Uint8Array(32))
    const code = await letIn(c, device, seed, waits, off)
    const { name, color, picture } = c.server
    const link = new Link(c.server.id, { name, color, picture }, c.addrs, seed)
    await link.join()
    const said = await link.ask('POST', '/api/v2/pairings/redeem', ['content-type', 'application/json'], new TextEncoder().encode(JSON.stringify({ code, device, platform: 'web' })))
    const body = await whole(said)
    if (said.status >= 300) throw new Unreached('refused', 'sign-in ' + said.status)
    link.token = (JSON.parse(body) as { token: string }).token
    return link
  }

  static async again(k: Kept): Promise<Link> {
    await wasm()
    const { id, addrs, seed, token, ...face } = k
    const link = new Link(id, face, addrs, seed)
    link.token = token
    link.remember = true
    await link.join()
    return link
  }

  /** Connects, and looks for a straight way while a relay is in use. One attempt at a time. */
  join(): Promise<void> {
    return (this.joining ??= this.reach().finally(() => { this.joining = undefined }))
  }

  private async reach(): Promise<void> {
    let how: string
    try { how = await this.way.connect(this.id, this.addrs) } catch (e) { throw new Unreached('unreachable', String(e)) }
    if (how !== 'direct') {
      const met = this.way.meet(this.id, this.addrs).then(() => null, (e: unknown) => e ?? 'no')
      // The person's own relay already works: a straight way that takes long is looked for meanwhile. A relay for
      // everybody carries nothing.
      if (how === 'relayed') await Promise.race([met, new Promise((done) => setTimeout(done, MEET_MS))])
      else { const no = await met; if (no) throw new Unreached('noway', String(no)) }
    }
    try { this.addrs = await this.way.whereabouts(this.id) } catch { /* the ones it has */ }
  }

  /** Asks the server, with this sign-in. Never a cookie. */
  async ask(method: string, path: string, headers: string[], body?: Uint8Array): Promise<Answer> {
    if (this.joining || !this.way.way(this.id)) await this.join()
    const all = this.token ? [...headers, 'authorization', 'Bearer ' + this.token] : headers
    return this.way.ask(this.id, method, path, all, body)
  }

  async signedIn(token: string): Promise<void> {
    this.token = token
    await this.save()
  }

  async save(): Promise<void> {
    if (this.remember) await keep({ ...this.face, used: Date.now(), id: this.id, addrs: this.addrs, seed: this.seed, token: this.token })
  }

  leave() { this.way.leave(this.id) }
}

/** A short answer's whole body, as text. */
export async function whole(a: Pick<Answer, 'next'>): Promise<string> {
  const pieces: Uint8Array[] = []
  for (let p; (p = await a.next());) pieces.push(p)
  return new TextDecoder().decode(await new Blob(pieces as BlobPart[]).arrayBuffer())
}
