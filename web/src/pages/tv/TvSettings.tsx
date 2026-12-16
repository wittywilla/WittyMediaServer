// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { Link, Navigate, Route, Routes, useParams } from 'react-router-dom'
import { ChooseFolderButton } from '../../components/FolderPicker'
import { api } from '../../api'
import { IconEdit, IconTv } from '../../icons'
import { toast, useApp } from '../../state'
import type { Channel } from './tvApi'
import { PageHead, Row, Section, Switch } from '../settings/ui'
import { forgetOwnerLook } from './look'
import { THEMES } from './tvThemes'
import { parseUpNext, UpNextFields } from './UpNextFields'
import { BugControls } from './LogoBugEditor'
import { cleanBug, DEFAULT_BUG, type LogoBug } from './logoBug'
import { tvDisplayChanged } from './tvDisplay'
import AdFields, { type AdCounts } from './AdFields'
import { useShortLibraries } from './VideoPicks'
import './tvsettings.css'
import LegalNote from '../../components/LegalNote'
import { t, tk, tn } from '../../i18n'

// Settings → Library channels & WittyTV: library channels and WittyTV's options. Tuners, IPTV and guide data
// are WittyTuner's own section (Settings → Live TV & tuners).
// Channels from the library are made and changed on their own page, /tv/channels.

export default function TvSettings() {
  return (
    <Routes>
      <Route index element={<Overview />} />
      <Route path="new" element={<MovedEditor />} />
      <Route path="edit/:id" element={<MovedEditor />} />
      <Route path="tuner/:id" element={<MovedTuner />} />
      <Route path="duplicates" element={<Navigate to="/settings/tuners/duplicates" replace />} />
      <Route path="*" element={<Navigate to="/settings/channels" replace />} />
    </Routes>
  )
}

function Overview() {
  return (
    <>
      <PageHead title={t('Library channels & WittyTV')} desc={t("Channels from your library and WittyTV's options. Tuners and IPTV, with their guide data, are under Live TV & tuners, and sit beside these in one guide.")}
        actions={<Link className="btn" to="/tv"><IconTv /> {t('Open the guide')}</Link>} />
      <LibraryChannels />
      <NewChannelAds />
      <TunersElsewhere />
      <Options />
      <LegalNote kind="tv" className="set-legal" />
      <LegalNote kind="logos" className="set-legal" />
    </>
  )
}

// ------------------------------------------------------------ library channels

// The channels themselves have a page of their own (ChannelsPage), so that this
// one holds only settings.
function LibraryChannels() {
  const [list, setList] = useState<Channel[] | null>(null)
  const [err, setErr] = useState('')
  useEffect(() => { api.get<Channel[]>('/channels').then(setList).catch((e) => setErr(e.message)) }, [])
  const on = list?.filter((c) => c.enabled).length || 0
  return (
    <Section title={tk('Channels from your library')} desc={t('Always-on channels made from your films and shows. Making and changing them, and the ones suggested from your library, are on their own page.')}>
      <Row label={t('Your channels')} desc={err ? t("The list couldn't be read: {error}", { error: err }) : list === null ? '' : list.length === 0 ? t('None yet.') : tn('{count} channel, {on} on the air.', '{count} channels, {on} on the air.', list.length, { on })}>
        <Link className="btn sm primary" to="/tv/channels"><IconEdit /> {t('Open the channel list')}</Link>
      </Row>
    </Section>
  )
}

// The commercials a new channel starts with, whichever app or suggestion makes it. The server
// applies them on create; the channel editor shows them filled in, to change for that channel.
function NewChannelAds() {
  const libs = useShortLibraries()
  const [s, setS] = useState<Record<string, string> | null>(null)
  useEffect(() => { api.get<Record<string, string>>('/tv/settings').then(setS).catch((e) => toast(e.message)) }, [])
  const put = async (patch: Record<string, string>) => {
    const before = s
    setS((x) => ({ ...(x || {}), ...patch }))
    try { setS(await api.put<Record<string, string>>('/tv/settings', patch)) } catch (e: any) { toast(e.message); setS(before) }
  }
  if (!s) return null
  const on = s.tvNewAds !== '0'
  const chosen = (s.tvNewAdsLibraries || '').split(',').map(Number).filter(Boolean)
  const all = chosen.length === 0
  // The last one stays ticked: none at all is the switch above.
  const ticked = all ? libs.length : chosen.length
  const toggle = (id: number, yes: boolean) => {
    const base = all ? libs.map((l) => l.id) : chosen
    const next = yes ? [...base, id] : base.filter((x) => x !== id)
    void put({ tvNewAdsLibraries: next.length === libs.length ? '' : next.join(',') })
  }
  const counts: AdCounts = { between: Number(s.tvNewAdsBetween), maxSeconds: Number(s.tvNewAdsMaxSeconds), breakEveryMin: Number(s.tvNewAdsBreakEveryMin), breakAds: Number(s.tvNewAdsBreakAds) }
  const setCounts = (p: AdCounts) => {
    const out: Record<string, string> = {}
    if (p.between !== undefined) out.tvNewAdsBetween = String(p.between)
    if (p.maxSeconds !== undefined) out.tvNewAdsMaxSeconds = String(p.maxSeconds)
    if (p.breakEveryMin !== undefined) out.tvNewAdsBreakEveryMin = String(p.breakEveryMin)
    if (p.breakAds !== undefined) out.tvNewAdsBreakAds = String(p.breakAds)
    void put(out)
  }
  return (
    <Section title={tk('Commercials on new channels')} desc={t('What a channel starts with when it is made: in the editor, with one click from a suggestion, or from any app. Each channel can change its own afterwards; channels you already have keep theirs.')}>
      <Row label={t('Start new channels with commercials')} desc={libs.length === 0 ? withLink(t('There is no commercials library yet. Add one in {link}, choosing the kind called Commercials.'), <Link to="/settings/libraries">{t('Libraries')}</Link>) : undefined}>
        <Switch checked={on} label={t('Start new channels with commercials')} onChange={(v) => void put({ tvNewAds: v ? '1' : '0' })} />
      </Row>
      {on && libs.length > 0 && (
        <>
          <Row label={t('From these libraries')} desc={all ? t('All of your commercials libraries, including ones you add later.') : tn('{count} of {total} library', '{count} of {total} libraries', chosen.length, { total: libs.length })} stack>
            <div className="tvs-chips" role="group" aria-label={t('From these libraries')}>
              {libs.map((l) => {
                const yes = all || chosen.includes(l.id)
                return <label key={l.id} className={'tvs-chip' + (yes ? ' on' : '')}><input type="checkbox" checked={yes} disabled={yes && ticked === 1} onChange={(e) => toggle(l.id, e.target.checked)} /> {l.name}</label>
              })}
            </div>
          </Row>
          <Row label={t('How many, and where')} stack>
            <AdFields f={counts} set={setCounts} />
          </Row>
        </>
      )}
    </Section>
  )
}

// Tuners, their channels and guide data are WittyTuner's own section of Settings.
function TunersElsewhere() {
  return (
    <Section title={tk('Tuners and IPTV')} desc={t("Live TV from tuners, IPTV playlists and streams, and guide data for their channels, are WittyTuner's.")}>
      <Row label={t('Live TV & tuners')} desc={t('Add and check tuners, choose their channels, and add guide data.')}>
        <Link className="btn sm primary" to="/settings/tuners"><IconTv /> {t('Open Live TV & tuners')}</Link>
      </Row>
    </Section>
  )
}

// A tuner's page is WittyTuner's now.
function MovedTuner() {
  const { id } = useParams()
  return <Navigate to={`/settings/tuners/tuner/${id}`} replace />
}

// Where the editor used to be, for bookmarks and links from before.
function MovedEditor() {
  const { id } = useParams()
  return <Navigate to={id ? `/tv/channels/${id}` : '/tv/channels/new'} replace />
}

// --------------------------------------------------------------------- options

// A sentence with a link in it: {link} in the words marks where it goes.
const withLink = (words: string, link: React.ReactNode) => { const [a, b = ''] = words.split('{link}'); return <>{a}{link}{b}</> }

// What a new viewer starts with. Someone's own choice comes first, then what their app theme
// suggests, and then this, so that's what it says.
function OwnerTheme({ s, set }: { s: Record<string, string>; set: (k: string, v: string) => Promise<void> }) {
  const current = s.tvTheme || ''
  return (
    <Row label={t('WittyTV theme for new viewers')} desc={withLink(t("What someone starts with until they choose. Their own choice in {link} or the guide's Look panel comes first, then what their app theme suggests, and then this. Custom is each viewer's own, so it isn't offered here."), <Link to="/settings/appearance#wittytv">{t('Settings, Appearance')}</Link>)}>
      <select className="select" value={current} onChange={(e) => { void set('tvTheme', e.target.value).then(forgetOwnerLook) }}>
        {!current && <option value="">{t('Classic')}</option>}
        {THEMES.filter((x) => x.id !== 'custom').map((x) => <option key={x.id} value={x.id}>{t(x.name)}</option>)}
      </select>
    </Row>
  )
}

// The channel logo over the picture, for every channel that doesn't keep its own. Saved a moment
// after the last change, so dragging a slider doesn't send a value for every step.
function DefaultBug({ s, set }: { s: Record<string, string>; set: (k: string, v: string) => Promise<void> }) {
  const [bug, setBug] = useState<LogoBug>(() => { try { return cleanBug(JSON.parse(s.tvLogoBug || 'null') || DEFAULT_BUG) } catch { return DEFAULT_BUG } })
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const change = (b: LogoBug) => {
    setBug(b)
    clearTimeout(timer.current)
    timer.current = setTimeout(() => void set('tvLogoBug', JSON.stringify(b)), 400)
  }
  return (
    <Row stack label={t('Channel logo over the picture')} desc={t("Each library channel's logo in a corner of the picture while it plays, as a broadcaster's. This is for every channel; a channel can keep its own in its editor.")}>
      <BugControls bug={bug} set={change} ch={{ name: t('Your channel') }} />
    </Row>
  )
}

function Options() {
  const { libraries } = useApp()
  const [s, setS] = useState<Record<string, string> | null>(null)
  const saved = useRef<Record<string, string>>({})
  useEffect(() => { api.get<Record<string, string>>('/tv/settings').then((v) => { setS(v); saved.current = v }).catch((e) => toast(e.message)) }, [])
  const set = async (k: string, v: string) => {
    setS((x) => ({ ...(x || {}), [k]: v }))
    if (saved.current[k] === v) return
    try { saved.current = await api.put<Record<string, string>>('/tv/settings', { [k]: v }) } catch (e: any) { toast(e.message); setS(saved.current) }
  }
  if (!s) return null
  return (
    <Section title={tk('Options')}>
      <OwnerTheme s={s} set={set} />
      <Row label={t('Channel logos')} desc={t("How WittyTV draws channel logos, for every viewer: in the guide, the channel cards and over the picture. White keeps them in one colour, white on dark and dark on light, so every logo reads on any theme. A logo that came out wrong can be fixed in its own logo editor.")}>
        <select className="select" value={s.tvLogoStyle === 'colour' ? 'colour' : 'white'} aria-label={t('Channel logos')} onChange={(e) => { void set('tvLogoStyle', e.target.value).then(tvDisplayChanged) }}>
          <option value="white">{t('White (one colour)')}</option>
          <option value="colour">{t('Colour, on a plate')}</option>
        </select>
      </Row>
      <Row label={t('Channel name under the logo')} desc={t("The channel's name under its logo, in the guide and over the picture, as well as the logo.")}>
        <Switch checked={s.tvLogoName === '1'} label={t('Channel name under the logo')} onChange={(v) => { void set('tvLogoName', v ? '1' : '0').then(tvDisplayChanged) }} />
      </Row>
      <DefaultBug s={s} set={set} />
      <Row label={t('Channel name on drawn logos')} desc={t("A channel with no logo of its own wears one WittyTV draws for it, matched to what it plays. With this on, the logo carries the channel's name, in the guide and over the picture. A logo you upload or pick always comes first.")}>
        <Switch checked={s.tvMadeLogoName !== '0'} label={t('Channel name on drawn logos')} onChange={(v) => void set('tvMadeLogoName', v ? '1' : '0')} />
      </Row>
      <Row label={t('Pass H.264 through')} desc={t('Video the browser can already play is sent as it is. Much lighter on the machine; turn it off only if channels stutter when shows change.')}>
        <Switch checked={s.tvCopyVideo === '1'} label={t('Pass H.264 through')} onChange={(v) => void set('tvCopyVideo', v ? '1' : '0')} />
      </Row>
      <Row label={t('Keep playing in the background, on new devices')} desc={t("Whether a channel carries on when a viewer switches to another tab or app. Each device can choose for itself in WittyTV's look and in the player; this is what one starts with.")}>
        <Switch checked={s.tvBackgroundPlay !== '0'} label={t('Keep playing in the background, on new devices')} onChange={(v) => void set('tvBackgroundPlay', v ? '1' : '0')} />
      </Row>
      <Row label={t('Start over on library channels')} desc={t('Viewers can start the programme on now from its beginning, pause, rewind and skip ad breaks, on a stream of their own while the channel carries on live for everyone else. Each viewer doing so uses one more conversion.')}>
        <Switch checked={s.tvStartOver !== '0'} label={t('Start over on library channels')} onChange={(v) => void set('tvStartOver', v ? '1' : '0')} />
      </Row>
      <Row label={t('Coming up next')} desc={t("What's on next, for every library channel that doesn't choose its own: a banner over the programme and a short screen before the next one.")} stack>
        <div id="coming-up-next"><UpNextFields name="server-upnext" value={parseUpNext(s.tvUpNext)} onChange={(u) => void set('tvUpNext', JSON.stringify(u))} /></div>
      </Row>
      <Row label={t('Find intros and credits after scans')} desc={t("Listens to new episodes in the background after a scan, so the banner can show as the credits start. Episodes whose credits are already known are left alone.")}>
        <Switch checked={s.tvFindCredits !== '0'} label={t('Find intros and credits after scans')} onChange={(v) => void set('tvFindCredits', v ? '1' : '0')} />
      </Row>
      <Row label={t('Pause buffer, library channels (minutes)')} desc={t('How far back viewers can pause and rewind. Kept on disk only while someone is watching.')}>
        <input className="input tvs-short" type="number" min={1} max={240} defaultValue={s.tvLibraryBufferMin} onBlur={(e) => void set('tvLibraryBufferMin', e.target.value)} />
      </Row>
      <Row label={t('Pause buffer, tuner channels (minutes)')} desc={t('The rolling buffer viewers pause and rewind a tuner channel in. An hour of HD can take a few gigabytes of disk, so it starts small.')}>
        <input className="input tvs-short" type="number" min={1} max={240} defaultValue={s.tvTunerBufferMin} onBlur={(e) => void set('tvTunerBufferMin', e.target.value)} />
      </Row>
      <Row label={t('Largest picture on channels')} desc={t("Height in lines; 0 uses the server's general limit. Lower is lighter on small machines.")}>
        <input className="input tvs-short" type="number" min={0} max={4320} defaultValue={s.tvMaxHeight} onBlur={(e) => void set('tvMaxHeight', e.target.value)} />
      </Row>
      <Row label={t('Recordings folder')} desc={s.dvrFolder || t('In the server’s data folder.')} stack>
        <div className="tvs-toolbar">
          <ChooseFolderButton className="btn sm" onPick={(p) => void set('dvrFolder', p)} label={t('Choose folder…')} />
          {s.dvrFolder && <button className="btn sm ghost" onClick={() => void set('dvrFolder', '')}>{t('Use the default')}</button>}
        </div>
      </Row>
      <Row label={t('Library to update after a recording')} desc={t('To see recordings in a library, choose a recordings folder inside it, and that library here.')}>
        <select className="select" value={s.dvrLibrary} onChange={(e) => void set('dvrLibrary', e.target.value)}>
          <option value="">{t('None')}</option>
          {libraries.map((l) => <option key={l.id} value={l.id}>{l.name}</option>)}
        </select>
      </Row>
    </Section>
  )
}
