// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The store's words (English under node, the app's own once it loads), so this file is tested on its own.
import { t, tn } from '../settings/store/words.ts'

// Post-update setup (docs/POST-UPDATE-SETUP.md): after a minor update an administrator updates or removes every
// module the server won't run, then may look at what's new. The words and the choices are worked out here, apart
// from the page, so postUpdateModel.test.mjs can hold them to the plan.

export type Situation = 'needs-update' | 'not-ready' | 'withdrawn' | 'refused' | 'offline'
export type ModuleChoice = { id: string; name: string; icon?: string; version: string; situation: Situation; offer?: string; why?: string; keptOff?: boolean }
export type WhatsNewCard = { id: string; title: string; body: string; link?: string; linkLabel?: string; image?: string; version: string }
export type PostUpdateView = {
  pending: boolean; from?: string; version: string; server: string
  modules: ModuleChoice[]; left: number
  whatsNew: WhatsNewCard[]; whatsNewHidden: boolean
  // When the server last looked at the catalogue (Unix ms); absent when it hasn't since it started.
  checkedAt?: number
}

// staleLook: the step looks at the catalogue again when it opens on a look older than this, so a version published
// since shows as Update without waiting for the server's next look.
export const STALE_LOOK = 5 * 60_000
export const staleLook = (checkedAt: number | undefined, now: number) => !checkedAt || now - checkedAt > STALE_LOOK

// The steps: Modules always (it can't be skipped), What's new only when there are cards for this admin.
export type StepId = 'modules' | 'whatsnew'
export const stepsFor = (v: Pick<PostUpdateView, 'whatsNew' | 'whatsNewHidden'>): StepId[] =>
  v.whatsNewHidden || v.whatsNew.length === 0 ? ['modules'] : ['modules', 'whatsnew']

// The row's main button, and whether Update or Switch is offered at all.
export type Main = 'update' | 'switch' | 'remove'
export function mainOf(c: ModuleChoice): Main {
  if (c.situation === 'needs-update' && c.offer) return 'update'
  if (c.situation === 'withdrawn' && c.offer) return 'switch'
  return 'remove'
}

// "Keep it off for now": only for a module with nothing to update it to. One with an update waits for Update or Remove,
// and a withdrawn one for Switch or Remove (it was taken back for security).
export const canKeepOff = (c: ModuleChoice) => !c.keptOff && (c.situation === 'not-ready' || c.situation === 'offline' || c.situation === 'refused')

// What a kept-off row says instead.
export const keptOffWords = (name: string) => t('Kept off for now. Everything else works, and {name} is offered here again once there\'s a version for this server.', { name })

// What the row says, in plain words.
export function rowWords(c: ModuleChoice): string {
  switch (c.situation) {
    case 'needs-update': return c.offer ? t('Made for an older version. {version} is ready for this one.', { version: c.offer }) : t('There\'s no version of {name} for this server yet.', { name: c.name })
    case 'not-ready': return t('There\'s no version of {name} for this server yet.', { name: c.name })
    case 'withdrawn': return t('The publisher withdrew this version because of a security problem.')
    case 'refused': return c.why || t('This server won\'t run this module.')
    case 'offline': return t('Can\'t check for updates right now.')
  }
  return c.why || ''
}

// keptWords: what Remove left behind, a library that needs the module. Nothing in it is lost.
export function keptWords(name: string, libraries: string[]): string {
  return libraries.length === 1
    ? t('Your library {library} is kept. It waits for {name} and carries on once {name} is installed again.', { library: libraries[0], name })
    : t('Your libraries {libraries} are kept. They wait for {name} and carry on once {name} is installed again.', { libraries: libraries.join(', '), name })
}

export const mainLabel = (c: ModuleChoice) => {
  switch (mainOf(c)) {
    case 'update': return t('Update')
    case 'switch': return t('Switch to {version}', { version: c.offer || '' })
  }
  return t('Remove')
}

// The promise every Remove makes.
export const keepsData = (name: string) => t('{name}\'s settings and saved data are kept. If you install it again later, it picks them up.', { name })

// Continue's line while modules are left.
export const leftWords = (n: number) => n === 0 ? t('All your modules are ready for this version') : tn('{count} module still needs a choice', '{count} modules still need a choice', n)

// How many have an update or a switch to offer, for "Update all".
export const updatable = (list: ModuleChoice[]) => list.filter((c) => mainOf(c) !== 'remove').length

// A "Show me" link may only lead to a page of this app.
export const safeLink = (link?: string) => !!link && link.startsWith('/') && !link.startsWith('//')
