// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Which steps first-time setup shows, and in what order. Nothing here touches the page or the network, so node tests
// load it. A module's own step is there only while the server says an installed module declares it.

/** The stages the server keeps track of (api/client/setup.yaml, SetupStep). */
export type Stage = 'welcome' | 'account' | 'modules' | 'media' | 'look' | 'ready'

export type Step = { id: string; stage: Stage; label: string; module?: { module: string; step: string } }

export type Facts = {
  /** Every choice gets a step of its own. */
  advanced: boolean
  /** The server asks where to keep its data. */
  askData: boolean
  moduleSteps: { module: string; step: string; label: string }[]
}

type Entry = [id: string, stage: Stage, label: string, only?: 'advanced' | 'askData']

// Each step's words are translated by id where they're shown (Setup.tsx).
const BEFORE: Entry[] = [
  ['welcome', 'welcome', 'Welcome'],
  ['locale', 'welcome', 'Language and time', 'advanced'],
  ['account', 'account', 'Account'],
  ['storage', 'account', 'Data folder', 'askData'],
  ['name', 'account', 'Server name', 'advanced'],
  ['people', 'account', 'People'],
  ['modules', 'modules', 'Modules'],
  ['media', 'media', 'Media'],
]
const AFTER: Entry[] = [
  // After the media: what comes over is looked up among the titles here.
  ['bring', 'media', 'Bring your things over'],
  ['details', 'media', 'Posters and details', 'advanced'],
  ['logos', 'media', 'Logos', 'advanced'],
  ['music', 'media', 'Lyrics and karaoke', 'advanced'],
  ['listings', 'media', 'Where to watch', 'advanced'],
  ['look', 'look', 'Look'],
  ['network', 'ready', 'Network', 'advanced'],
  ['remote', 'ready', 'Away from home', 'advanced'],
  ['twostep', 'ready', 'Two-step sign-in', 'advanced'],
  ['ready', 'ready', 'Ready'],
]

export function plan(f: Facts): Step[] {
  const has = ([, , , only]: Entry) => !only || (only === 'advanced' ? f.advanced : f.askData)
  const step = ([id, stage, label]: Entry): Step => ({ id, stage, label })
  const modules = f.moduleSteps.map((m): Step => ({ id: `module:${m.module}:${m.step}`, stage: 'media', label: m.label, module: { module: m.module, step: m.step } }))
  return [...BEFORE.filter(has).map(step), ...modules, ...AFTER.filter(has).map(step)]
}

/** Before there is an account only these can be shown, and once there is one they are gone. */
export const beforeAccount = (id: string) => id === 'welcome' || id === 'locale' || id === 'account'

/**
 * Where to be: the step asked for, else the first one after the account. A step that went away (its module was removed)
 * gives the media step.
 */
export function currentStep(steps: Step[], wanted: string, signedIn: boolean): Step {
  const found = steps.find((s) => s.id === wanted)
  if (found && signedIn !== beforeAccount(found.id)) return found
  if (!signedIn) return steps[0]
  return (wanted.startsWith('module:') ? steps.find((s) => s.id === 'media') : steps.find((s) => !beforeAccount(s.id)))!
}

/** The stages done once the person is at `stage`, for the server to keep. */
export function doneBefore(stage: Stage): Stage[] {
  const all: Stage[] = ['welcome', 'account', 'modules', 'media', 'look', 'ready']
  return all.slice(0, all.indexOf(stage))
}
