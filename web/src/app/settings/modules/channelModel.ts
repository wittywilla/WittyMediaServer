// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The rules of module release channels: what the server says about them, and what a choice comes to before it is made.
// Nothing here draws or asks, so node tests load it. The shapes are those of api/client/store.yaml (ModuleChannels).

export type Channel = 'nightly' | 'testing' | 'alpha' | 'beta' | 'stable'

export type ChannelInstall = { channel: Channel; version: string; shown: string; older?: boolean }
export type ChannelNewest = { channel: Channel; inProgress: boolean; version?: string; shown?: string; publishedAt?: string; installs?: ChannelInstall }
export type ChannelWait = { channel: Channel; version?: string; why: string; words: string }
export type FollowedChannel = { id: string; name: string; version: string; shown: string; channel?: Channel; follows: Channel; newest: ChannelNewest[]; waiting?: ChannelWait }
export type ModuleChannels = { default: Channel; modules: FollowedChannel[] }

/** Whether a channel holds builds that may well break, which is said beside it. */
export const risky = (c: Channel) => c === 'nightly' || c === 'testing' || c === 'alpha'

export const newestOn = (m: FollowedChannel, c: Channel): ChannelNewest | undefined => m.newest.find((n) => n.channel === c)

/** How many of these modules have a build of exactly this channel, and when the latest of them came out. */
export function published(modules: FollowedChannel[], c: Channel): { count: number; latest?: string } {
  const on = modules.map((m) => newestOn(m, c)).filter((n) => !!n?.version)
  const dates = on.map((n) => n!.publishedAt).filter((x): x is string => !!x).sort()
  return { count: on.length, latest: dates[dates.length - 1] }
}

/** What a choice of channel does to one module: it moves to a build, or stays as it is. */
export type Outcome =
  | { kind: 'moves'; name: string; from: string; to: string; older: boolean; from_channel?: Channel }
  | { kind: 'nothing-published'; name: string; from: string }
  | { kind: 'stays'; name: string; from: string }

export function outcome(m: FollowedChannel, to: Channel): Outcome {
  const n = newestOn(m, to)
  if (n?.installs) return { kind: 'moves', name: m.name, from: m.shown, to: n.installs.shown, older: !!n.installs.older, ...(n.installs.channel !== to ? { from_channel: n.installs.channel } : {}) }
  return { kind: n?.version ? 'stays' : 'nothing-published', name: m.name, from: m.shown }
}

export type Plan = {
  channel: Channel
  risky: boolean
  /** Some module moves to a build older than the one it has. */
  older: boolean
  outcomes: Outcome[]
}

const plan = (channel: Channel, modules: FollowedChannel[]): Plan => {
  const outcomes = modules.map((m) => outcome(m, channel))
  return { channel, risky: risky(channel), older: outcomes.some((o) => o.kind === 'moves' && o.older), outcomes }
}

/** What choosing a channel for one module does. No choice is following the server's. */
export const planModule = (m: FollowedChannel, choice: Channel | undefined, serverDefault: Channel): Plan => plan(choice ?? serverDefault, [m])

/** What changing the server's channel does: it moves the modules that have none of their own, and no others. */
export function planDefault(all: ModuleChannels, to: Channel): Plan & { own: number } {
  const followers = all.modules.filter((m) => !m.channel)
  return { ...plan(to, followers), own: all.modules.length - followers.length }
}
