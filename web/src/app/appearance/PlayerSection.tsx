// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing and moving on this device, and the choices of this kind that follow a profile everywhere.

import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { num, t } from '../../i18n'
import type { PlayerLook } from '../../sdui/screens'
import { setTvMode, useTvMode } from '../../tvmode/mode'
import { LinkButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { DENSITIES, setDensity, useDensity, type Density } from '../../ui/density'
import { Input, Select, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeMyPreferences, getMyPreferences, type PreferencesChange } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { deviceSwitch, setDeviceSwitch, type DeviceSwitch } from '../player/quality'
import { canQuiet, useQuietHours } from '../player/quietSound'
import { SUBTITLE_SIZES, SUBTITLE_STYLES } from '../player/subtitles'
import { useSession } from '../session'
import { changeLook, readLook } from './accountLook'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'

export function PlayerSection() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getMyPreferences(http))
  useChanges(['me'], reload)
  const density = useDensity()
  const tv = useTvMode()
  const go = useNavigate()
  const [here, setHere] = useState(() => ({ backgroundPlay: deviceSwitch('backgroundPlay'), autoQuality: deviceSwitch('autoQuality') }))
  const keep = (name: DeviceSwitch, on: boolean) => { setDeviceSwitch(name, on); setHere((was) => ({ ...was, [name]: on })) }
  const names: Record<Density, string> = { comfortable: t('Comfortable'), compact: t('Compact'), spacious: t('Spacious') }
  const change = async (c: PreferencesChange) => {
    try { set(await changeMyPreferences(http, c)) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section id="player" title={t('Playing on this device')} desc={t('How this device shows and plays things.')}>
      <Row label={t('Video quality')} desc={t('The picture size videos play at here, at home and away.')}>
        <LinkButton to="/settings/quality">{t('Choose quality…')}</LinkButton>
      </Row>
      <Row label={t('Automatic picture quality')} desc={t('Where a stream comes in several qualities, as live TV can, the picture follows the connection. Off holds the best one. Only on this device.')}>
        <Switch label={t('Automatic picture quality')} checked={here.autoQuality} onChange={(on) => keep('autoQuality', on)} />
      </Row>
      <Row label={t('Keep playing in the background')} desc={t('Off pauses a video when you switch to another tab or app, and goes on when you come back. Only on this device.')}>
        <Switch label={t('Keep playing in the background')} checked={here.backgroundPlay} onChange={(on) => keep('backgroundPlay', on)} />
      </Row>
      <QuietRows />
      <Row label={t('Spacing')} desc={t('How closely things sit on this device. Touch screens keep their full-size buttons.')}>
        <Segmented<Density> label={t('Spacing')} value={density} onChange={setDensity} options={DENSITIES.map((v) => ({ value: v, label: names[v] }))} />
      </Row>
      <Row label={t('TV mode')} desc={t('Laid out and driven with a remote or a controller, for a screen across the room. Only on this device.')}>
        <Switch label={t('TV mode')} checked={tv} onChange={(on) => { setTvMode(on); if (on) void go('/') }} />
      </Row>
      {failed && !value ? <LoadFailed what={t('Your choices')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : (
        <>
          <Row label={t('Moving posters')} desc={t('Posters lean toward the pointer, or settle in as a remote reaches them. Follows you to your other devices.')}>
            <Switch label={t('Moving posters')} checked={value.posterTilt} onChange={(posterTilt) => void change({ posterTilt })} />
          </Row>
          <Row label={t('Moving backgrounds')} desc={t('A song, album or title with a canvas plays it behind its page. Off shows the still artwork. Follows you to your other devices.')}>
            <Switch label={t('Moving backgrounds')} checked={value.canvases} onChange={(canvases) => void change({ canvases })} />
          </Row>
          <Row label={t('Key legend')} desc={t('The keys along the bottom of the screen. Off hides them; the keys still work. Follows you to your other devices.')}>
            <Switch label={t('Key legend')} checked={value.keyLegend} onChange={(keyLegend) => void change({ keyLegend })} />
          </Row>
          <Row label={t('Legal notices')} desc={t('At the foot of a page. Follows you to your other devices.')}>
            <Switch label={t('Legal notices')} checked={value.legalNotes} onChange={(legalNotes) => void change({ legalNotes })} />
          </Row>
          <Row label={t('Watching with others')} desc={t('Others here may count you in when they look for something to watch, and mark what you watched together.')}>
            <Switch label={t('Watching with others')} checked={value.together} onChange={(together) => void change({ together })} />
          </Row>
          <Row label={t('Episodes you haven’t seen')} desc={t('Leave out what gives the story away, until you start one. Follows you to your other devices.')}>
            <Segmented label={t('Episodes you haven’t seen')} value={value.spoilers} onChange={(spoilers) => void change({ spoilers })}
              options={[{ value: 'shown', label: t('Shown') }, { value: 'hidden', label: t('No picture or summary') }, { value: 'namesToo', label: t('No name either') }]} />
          </Row>
        </>
      )}
      <PlayerChoices />
    </Section>
  )
}

// Between two times, loud parts of a video are played softer (app/player/quietSound.ts).
function QuietRows() {
  const [hours, change] = useQuietHours()
  const can = canQuiet()
  const time = (label: string, value: string, set: (v: string) => void) => (
    <Row label={label}><Input type="time" aria-label={label} value={value} onChange={(e) => { if (e.target.value) set(e.target.value) }} /></Row>
  )
  return (
    <>
      <Row label={t('Quiet hours')} desc={can ? t('Between two times, loud parts of a video are played softer and voices are kept. Only on this device.') : t('This browser can’t do this.')}>
        <Switch label={t('Quiet hours')} checked={can && hours.on} disabled={!can} onChange={(on) => change({ on })} />
      </Row>
      {can && hours.on && <>
        {time(t('Quiet from'), hours.from, (from) => change({ from }))}
        {time(t('Quiet until'), hours.to, (to) => change({ to }))}
      </>}
    </>
  )
}

// How videos look while they play. Kept with the account (PUT replaces the whole, so what is kept is read first).
function PlayerChoices() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => readLook(http))
  useChanges(['me'], reload)
  if (failed && !value) return <LoadFailed what={t('Your player choices')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const p = value.player ?? {}
  const change = async (patch: PlayerLook) => {
    set({ ...value, player: { ...p, ...patch } })
    try { set(await changeLook(http, patch)) } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  const pick = <T extends string | number>(label: string, v: T, options: [T, string][], on: (v: T) => void, desc?: string) => (
    <Row label={label} desc={desc}>
      <Select aria-label={label} value={String(v)} onChange={(e) => { const next = options.find(([o]) => String(o) === e.target.value); if (next) on(next[0]) }}
        options={options.map(([value, name]) => ({ value: String(value), label: name }))} />
    </Row>
  )
  const flag = (label: string, on: boolean, set: (v: boolean) => void, desc?: string) => (
    <Row label={label} desc={desc}><Switch label={label} checked={on} onChange={set} /></Row>
  )
  return (
    <>
      <h3>{t('While a video plays')}</h3>
      <p className="muted">{t('Follows you to your other devices. One video or disc can be set on its own from the player.')}</p>
      {pick(t('Control bar'), p.controls ?? 'auto', [['auto', t('Automatic')], ['detailed', t('Detailed')], ['simple', t('Simple')]], (controls) => void change({ controls }), t('Automatic is simple on a phone or tablet, and detailed on a wide screen.'))}
      {flag(t('Seek bar'), p.seekBar ?? true, (seekBar) => void change({ seekBar }))}
      {flag(t('Chapter marks'), p.chapterMarks ?? true, (chapterMarks) => void change({ chapterMarks }))}
      {pick<0 | 2 | 3.5 | 6>(t('Hide the controls after'), p.hideAfter ?? 3.5, [[2, t('{n} s', { n: num(2) })], [3.5, t('{n} s', { n: num(3.5) })], [6, t('{n} s', { n: num(6) })], [0, t('Never')]], (hideAfter) => void change({ hideAfter }))}
      {pick(t('Picture'), p.picture ?? 'fit', [['fit', t('Fit')], ['fill', t('Fill screen')]], (picture) => void change({ picture }))}
      {pick(t('Subtitle size'), p.subtitleSize ?? 1, SUBTITLE_SIZES(), (subtitleSize) => void change({ subtitleSize }))}
      {pick(t('Subtitle style'), p.subtitleStyle ?? 'shaded', SUBTITLE_STYLES(), (subtitleStyle) => void change({ subtitleStyle }))}
      <h3>{t('Discs and remote')}</h3>
      {flag(t('Disc remote'), p.remote ?? false, (remote) => void change({ remote }))}
      {pick(t('Remote style'), p.remoteStyle ?? 'floating', [['floating', t('Floating')], ['bar', t('Above the timeline')], ['barBelow', t('Below the timeline')]], (remoteStyle) => void change({ remoteStyle }))}
      {flag(t('Forced captions'), p.forcedSubs ?? true, (forcedSubs) => void change({ forcedSubs }), t('Signs and foreign-language lines a disc shows even with subtitles off.'))}
      {flag(t('Disc restrictions'), p.discLocks ?? true, (discLocks) => void change({ discLocks }), t('Obey a disc’s bans on seeking and skipping, as a disc player does.'))}
      {pick(t('Pause the movie while the scenes are open'), p.scenesPause ?? 'touch', [['touch', t('Phones and TVs')], ['always', t('Every screen')]], (scenesPause) => void change({ scenesPause }))}
    </>
  )
}
