// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../i18n'
import { IconLock } from '../icons'
import { useTvMode } from '../tvmode/mode'
import { Avatar } from '../ui/Avatar'
import { Segmented } from '../ui/Choice'
import { AVATAR_COLOUR_NAMES, AVATAR_NAMES, avatarColourOf, avatarLabel, AvatarShape, parseAvatar } from '../ui/avatars'
import type { Picture, PictureColour, PictureShape, Profile, Role } from './api/client.generated'
import './who.css'

/** A picture as the shared avatar parts take it: "shape:colour". */
export const pictureText = (p?: Picture) => (p ? `${p.shape}:${p.colour}` : undefined)

/** What to call someone. */
export const shownName = (a: { name: string; displayName?: string }) => a.displayName || a.name

/** An account's picture, or its first letter. */
export function ProfilePicture({ who, big }: { who: { name: string; displayName?: string; picture?: Picture }; big?: boolean }) {
  return <Avatar name={shownName(who)} avatar={pictureText(who.picture)} big={big} />
}

function kindTag(role: Role) {
  if (role === 'kids') return <span className="who-kind kind-kids">{t('Kids')}</span>
  if (role === 'guest') return <span className="who-kind kind-guest">{t('Guest')}</span>
  return null
}

/** How the picker is drawn: compact tiles, big pictures, or rows. */
export type ProfileView = 'grid' | 'large' | 'list'
const VIEW_KEY = 'wms.who.view'

/** The view chosen on this device, and a way to choose another. */
export function useProfileView(): [ProfileView, (v: ProfileView) => void] {
  const [view, setView] = useState<ProfileView>(() => {
    try { const kept = localStorage.getItem(VIEW_KEY); return kept === 'large' || kept === 'list' ? kept : 'grid' } catch { return 'grid' }
  })
  return [view, (v) => {
    setView(v)
    try { localStorage.setItem(VIEW_KEY, v) } catch { /* no storage: it holds until the page closes */ }
  }]
}

export function ProfileViewSwitch({ value, onChange }: { value: ProfileView; onChange: (v: ProfileView) => void }) {
  return <Segmented className="who-views" label={t('How accounts are shown')} value={value} onChange={onChange}
    options={[{ value: 'grid', label: t('Grid') }, { value: 'large', label: t('Large') }, { value: 'list', label: t('List') }]} />
}

/** "Who's watching?": a tile for each profile. */
export function ProfileGrid({ profiles, pick, current, view = 'grid' }: { profiles: Profile[]; pick: (p: Profile) => void; current?: string; view?: ProfileView }) {
  // On a TV the name to sign in with shows under a name that differs from it, as in the apps.
  const tv = useTvMode()
  return (
    <ul className="who-grid" role="list" data-view={view}>
      {profiles.map((p, i) => (
        <li key={p.id}>
          <button type="button" className="who-tile" autoFocus={i === 0} aria-current={p.id === current || undefined} onClick={() => pick(p)}>
            <ProfilePicture who={p} big />
            <span className="who-name">{shownName(p)}</span>
            {tv && shownName(p) !== p.name && <span className="who-user">@{p.name}</span>}
            {view !== 'list' ? kindTag(p.role) : (
              <span className="who-marks">
                {p.needsPassword && <span className="who-lock"><IconLock /><span className="who-said">{t('Needs a password')}</span></span>}
                {kindTag(p.role)}
              </span>
            )}
          </button>
        </li>
      ))}
    </ul>
  )
}

/** Choosing a picture: none (the first letter), or a shape in a colour. */
export function PicturePicker({ value, onChange, own }: { value?: Picture; onChange: (p: Picture | undefined) => void; own?: boolean }) {
  const colour: PictureColour = value?.colour ?? 'blue'
  return (
    <fieldset className="pc-avatars">
      <legend>{t('Picture')}</legend>
      <div className="pc-avatar-grid" role="radiogroup" aria-label={t('Picture')}>
        <button type="button" role="radio" aria-checked={!value} className={'pc-avatar none' + (!value ? ' on' : '')} onClick={() => onChange(undefined)}>{own ? t('Your initial') : t('Their initial')}</button>
        {AVATAR_NAMES.map((shape) => {
          const drawn = parseAvatar(`${shape}:${colour}`)
          const on = value?.shape === shape
          return (
            <button key={shape} type="button" role="radio" aria-checked={on} aria-label={avatarLabel(shape)} className={'pc-avatar' + (on ? ' on' : '')} onClick={() => onChange({ shape: shape as PictureShape, colour })}>
              <span className="avatar-tile" style={{ background: drawn?.background }}><AvatarShape shape={drawn?.shape ?? ''} /></span>
            </button>
          )
        })}
      </div>
      {value && (
        <div className="pc-avatar-grid" role="radiogroup" aria-label={t('Colour')}>
          {AVATAR_COLOUR_NAMES.map((c) => (
            <button key={c} type="button" role="radio" aria-checked={colour === c} aria-label={avatarLabel(c)} className={'pc-colour' + (colour === c ? ' on' : '')} onClick={() => onChange({ shape: value.shape, colour: c as PictureColour })}>
              <span style={{ background: avatarColourOf(c) }} />
            </button>
          ))}
        </div>
      )}
    </fieldset>
  )
}
