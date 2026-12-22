// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../i18n'
import { useTvMode } from '../tvmode/mode'
import { Avatar } from '../ui/Avatar'
import { AVATAR_COLOUR_NAMES, AVATAR_NAMES, avatarColourOf, avatarLabel, AvatarShape, parseAvatar } from '../ui/avatars'
import type { Picture, PictureColour, PictureShape, Profile, Role } from './api/client.generated'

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

/** "Who's watching?": a tile for each profile. */
export function ProfileGrid({ profiles, pick, current }: { profiles: Profile[]; pick: (p: Profile) => void; current?: string }) {
  // On a TV the name to sign in with shows under a name that differs from it, as in the apps.
  const tv = useTvMode()
  return (
    <ul className="who-grid" role="list">
      {profiles.map((p, i) => (
        <li key={p.id}>
          <button type="button" className="who-tile" autoFocus={i === 0} aria-current={p.id === current || undefined} onClick={() => pick(p)}>
            <ProfilePicture who={p} big />
            <span className="who-name">{shownName(p)}</span>
            {tv && shownName(p) !== p.name && <span className="who-user">@{p.name}</span>}
            {kindTag(p.role)}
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
