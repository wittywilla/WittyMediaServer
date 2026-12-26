// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The components of a server-driven page (SDUI 9: screens.ts), drawn
// with this app's own widgets and classes, so a page looks like the rest of the app. Each
// takes a view from the layout step (../model.ts) and draws what the view says: the text
// parts, their line limits, the picture, the role and label. Nothing here works out what
// to show.

import { useNearCards } from './longGrid'
import { eachArtistOnce, notAbove, pictureMark, stillOf, VIDEO_ROWS } from '../musicFront'
import { fitted } from './pictureWidth'
import { createPortal } from 'react-dom'
import { createContext, Fragment, lazy, memo, Suspense, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { Link, useNavigate } from 'react-router-dom'
import { requestPlay } from '../../app/music/request'
import { media, origin, poster, slot, useHost, type SongTools } from '../host'
import { Placeholder } from '../../ui/Placeholder'
import { QrCode } from '../../components/QrCode'
import { countWords } from '../../libraryNouns'
import { IconBell, IconCheck, IconClose, IconDown, IconInfo, IconLeft, IconMic, IconMore, IconPause, IconPlay, IconRight, IconSearch, IconStar } from '../../icons'
import { IconButton } from '../../ui/Button'
import { listen, voiceSearchAvailable } from '../../voice'
import { Menu, type MenuEntry } from '../../ui/Menu'
import { Pop } from '../../ui/Pop'
import { tokenVar } from '../../themeOverrides'
import { Tabs as TabStrip } from '../../ui/Choice'
import { Select } from '../../ui/Field'
import { appsOwn, menuOf, splitActions, titleBar, useTitleActions } from './detailActions'
import { DockView } from './DockView'
import { CodeView, CountdownView, LogBox, ProgressView, TableView } from './data'
import { ServerKeyLegend } from '../../ui/KeyLegend'
import { safeLink as safeHref } from '../../safeLink'
import { buttonsOf, cardGap, choiceOf, CREDITS_FIND_FROM, creditGroups, creditLines, creditMatches, firstOf, gridColumns, initials, placeholders, type View, type ViewOf, ROW_FILTERS, itemsAt, jumpedOf } from '../model'
import { FORMS, GameForm } from './GameForm'
import { arrangeTabs, consolesOf, dotFor, focusedOf, foundNothing } from '../playModel'
import { plan } from '../routes'
import type { Action, ActionButton, ComponentProps, Document, Fact, GridProps, LabelledAction, Node, Picture as PictureRef, SeasonTab } from '../screens'
import { drawn, focusOf, px, stop, usePage, usePress, AfterSearch, BeforeAsk, GreetingButtons } from './context'
import { kindIcon, sduiIcon } from './icons'
import { GameArtContext, RowLayoutContext, TabsContext, useGlyph } from './glyphs'
import { chooseEpisodeView, type EpisodeView } from '../extras/episodeView'
import { putView } from '../client'
import { toast } from '../../ui/Toast'
import { ControlRows, ControlView, FormView, useShown } from './forms'
import { controlOf } from '../controlsModel'
import { Markdown } from './markdown'
import { TimeGridView } from './TimeGrid'
import { WidgetGridView } from './widgets'
import { pointerChooser } from '../../ui/pointerChoose'
import { CardRouteContext } from './cardRoute'
import { useWash } from './Wash'
import { CoverFlow, coverSection } from './CoverFlow'
import { ActionMenu, type Entry } from './CardMenu'
import { PickCell, PickContext } from './pick'
import { pickedOf } from '../selection'
import { gameTitleLabel, gameTitleParts, titleLang } from './titles'
import { useGameTitlePref } from './useGameTitles'
import { t, tn, tx, bidi } from '../../i18n'
import { setWords } from '../words'
import { contrast } from '../../ui/themeMaker'

// The layout step (model.ts) is also run by node's tests, so it is handed the app's words here.
setWords(t, tn, tx, bidi)

// A card's place in its list, counting the cards not loaded yet, so a reader says "2 of 120" and not "2 of 20".
// With every card drawn the browser counts them itself.
// The gear and its style come with a show's page, not with every page.
const ViewGear = lazy(() => import('../../ui/ViewGear'))
const placeIn = (i: number, drawn: number, total?: number) => (total && total > drawn ? { 'aria-posinset': i + 1, 'aria-setsize': total } : {})


type CardDrawn = ViewOf<'Card'>
type CollectionView = ViewOf<'Shelf' | 'Carousel' | 'Grid'>
const cardsOf = (view: View): CardDrawn[] => view.children.filter((c): c is CardDrawn => c.type === 'Card')

// A node's theme scope: the colour tokens it overrides, for it and everything in it.
export function scopeStyle(node: { tokens?: Record<string, string> } | undefined): CSSProperties | undefined {
  const tokens = node?.tokens
  if (!tokens || !Object.keys(tokens).length) return undefined
  const out: Record<string, string> = {}
  for (const [name, value] of Object.entries(tokens)) {
    if (!/^[a-zA-Z][a-zA-Z0-9]*$/.test(name) || !/^#[0-9a-fA-F]{3,8}$|^rgba?\([\d\s.,%/]+\)$/.test(value)) continue
    out[tokenVar(name)] = value
    const hex = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value)
    if (hex && (name === 'bg' || name === 'accent')) out[`--${name}-rgb`] = hex.slice(1).map((h) => parseInt(h, 16)).join(' ')
    if (name === 'accent') {
      // A module names one colour and never saw the theme it lands in: its words and its focus ring lean towards the
      // theme's own text colour, so they are read on any ground, and what stands on it is black or white, whichever reads.
      out['--focus'] = `color-mix(in srgb, ${value} 65%, var(--fg))`
      out['--accent-text'] = tokens.accentText || `color-mix(in srgb, ${value} 45%, var(--fg))`
      if (hex && !tokens.accentFg) out['--accent-fg'] = contrast(value, '#ffffff') >= contrast(value, '#000000') ? '#ffffff' : '#000000'
    }
  }
  return out as CSSProperties
}

const clamp = (lines: number | undefined): CSSProperties | undefined => (lines && lines > 0 ? { WebkitLineClamp: lines } : undefined)
const clampClass = (lines: number | undefined) => (lines && lines > 0 ? ' sdui-clamp' : '')

// The picture a card or block asks for: the address as the server wrote it.
const picture = (image: PictureRef | undefined) => (image?.url.startsWith('/api/') ? media(image.url) : '')
// One that covers the page's width: no larger than this window shows. Nothing across a page is taller than most of the window.
const wide = (image: PictureRef | undefined) => (image?.url.startsWith('/api/') ? media(fitted(image.url, { width: window.innerWidth, height: window.innerHeight * 0.8, ratio: window.devicePixelRatio })) : '')
// A game's cover for drawing it in its case: the card's own picture when that is the cover, else the game's cover (a wide row such as
// Jump back in sends a backdrop, which isn't what goes on a cartridge's label).
const coverOf = (p: ComponentProps['Card']) =>
  (p.image?.kind === 'poster' ? picture(p.image) : poster(p.itemId || '', 480))

// Without a picture, a titled thing gets the colour of its own the app's other pages give
// it (Placeholder); a thing with an icon, or no title, gets that icon on a plain ground.
function Picture({ image, kind, icon, contain, title, whole, onFail }: { image: PictureRef | undefined; kind?: string; icon?: string; contain?: boolean; title?: string; whole?: boolean; onFail?: (src: string) => void }) {
  const src = picture(image)
  const [failed, setFailed] = useState(false)
  useEffect(() => setFailed(false), [src])
  // In a wide card, a picture that turns out to be upright or square is shown whole: cut to the card's shape it loses its title.
  const [upright, setUpright] = useState(false)
  // A photo with no picture to show says so: an empty box looks like one still on its way. Its page offers the file.
  if (kind === 'photo' && !icon && (!src || failed)) return <span className="sdui-noart sdui-nophoto">{sduiIcon('photo')}<span>{t('This picture can’t be shown here.')}</span></span>
  // Someone with no picture is shown by their initials.
  const fill = title && !icon ? <Placeholder title={title} label={kind === 'person' || kind === 'artist' ? initials(title) : undefined} /> : <span className="sdui-noart" data-fallback={icon ? undefined : ''} aria-hidden="true">{icon ? sduiIcon(icon) : kindIcon(kind)}</span>
  if (!src || failed) return fill
  return <>{fill}<img className={contain ? 'sdui-contain' : whole && upright ? 'sdui-whole' : undefined} src={src} alt="" loading="lazy" decoding="async" onLoad={(e) => setUpright(e.currentTarget.naturalWidth < e.currentTarget.naturalHeight * 1.2)} onError={() => { setFailed(true); onFail?.(src) }} /></>
}

const guidePicture = (image: PictureRef | undefined, title?: string, contain?: boolean) => <Picture image={image} title={title} contain={contain} icon={contain ? 'channel' : undefined} />

// ---------------------------------------------------------------- anything pressable

// A thing a person can act on: a link when it goes somewhere in the app, so it can be
// opened in a new tab, and a button otherwise.
// part: it is one part of what the node is drawn as, which is marked itself.
function Pressable({ view, className, children, label, style, first, title, part }: { view: View; className?: string; children: ReactNode; label?: string; style?: CSSProperties; first?: boolean; title?: string; part?: boolean }) {
  const page = usePress() // not the page: it changes with every page of items, and every card would draw again
  const route = useContext(CardRouteContext)
  const node = view.node
  const step = plan(node.action, { externalLinks: page.externalLinks })
  const focusable = (node.type === 'Card' || node.type === 'ListItem') && node.props?.focusable === true
  const common = {
    ...(part ? { 'data-press': '' } : drawn(view)), className, style, title,
    'data-style': view.type === 'Card' ? view.node.props?.style : undefined,
    'data-native': node.action?.type === 'native' ? node.action.to : undefined,
    ...focusOf(node),
    'data-card-id': view.type === 'Card' ? node.id : undefined,
    'data-tv-first': first || node.focus?.default || undefined,
    'aria-label': label ?? (view.label || undefined),
    onContextMenu: view.type === 'Card' && !page.inert ? (e: React.MouseEvent) => { e.preventDefault(); page.menu(view, { x: e.clientX, y: e.clientY }) } : undefined,
  }
  // Someone in a list that is operated by OK (the lobby) is a stop even with nowhere to go.
  // A card is a button wherever it is (one with nothing to do is a button that is off); other things with nothing to do
  // are what they say.
  if (step.do === 'nothing' || page.inert) {
    if (view.type === 'Card' && !page.inert) return <div {...common} role="button" aria-disabled="true" tabIndex={focusable || node.focus ? 0 : undefined}>{children}</div>
    return <div {...common} role={view.type === 'ListItem' ? undefined : 'group'} tabIndex={focusable && !page.inert ? 0 : undefined}>{children}</div>
  }
  // A button whose command the server doesn't carry out yet: still a stop, so that a remote can move past it and a
  // screen reader says it is there and off.
  if (node.type === 'Button' && node.props?.disabled === true) return <button type="button" {...common} aria-disabled="true" data-off={node.action?.op}>{children}</button>
  if (step.do === 'go') return <Link {...common} to={view.type === 'Card' ? route(step.to) : step.to}>{children}</Link>
  if (step.do === 'open') return <a {...common} href={safeHref(step.url) || undefined} target="_blank" rel="noopener noreferrer">{children}</a>
  return <button type="button" {...common} onClick={() => page.act(node.action, view)}>{children}</button>
}

// ---------------------------------------------------------------- a music library's front page

// The rows the server puts above a music library's tabs (wms-screens, music_rows), by their section's id
// (music-home.css). `quick` is a compact grid of wide tiles; the rest are rows of covers.
const MUSIC_HOME = ['quick', 'made-for-you', 'mixes', 'newest', 'rediscover', 'most-played', 'played-lately', 'liked', 'your-artists', 'more-by']
const QUICK_TILES = 8
const MusicHomeContext = createContext('')

// The mixes of a row by card id: each one's color, its place in the row, and its cover. A cover that the card before shows
// already is left out, so none stands twice side by side.
type MixArtOf = { tint: number; src: string }
const NO_MIXES: ReadonlyMap<string, MixArtOf> = new Map()
const MixContext = createContext(NO_MIXES)
function mixArt(home: string, cards: CardDrawn[]): ReadonlyMap<string, MixArtOf> {
  if (home !== 'mixes' && home !== 'made-for-you') return NO_MIXES
  let before = ''
  return new Map(cards.map((c, i) => {
    const src = picture(c.node.props?.image)
    const mark = src && pictureMark(src)
    const taken = mark !== '' && mark === before
    before = taken ? '' : mark
    return [c.id, { tint: i % 6, src: taken ? '' : src }]
  }))
}
// A mix: a cover from its own albums under its name on the mix's color; with no cover, the color and the name.
function MixArt({ art, name }: { art: MixArtOf; name: string }) {
  const [failed, setFailed] = useState('')
  const src = failed === art.src ? '' : art.src
  return (
    <span className="sdui-mh-mix" data-tint={art.tint} data-cover={src ? '' : undefined} aria-hidden="true">
      {src && <img src={src} alt="" loading="lazy" decoding="async" onError={() => setFailed(src)} />}
      <span><bdi>{name}</bdi></span>
    </span>
  )
}
/** A genre as its files write it ("jazz"), with a capital first letter. */
const capital = (name: string) => name.replace(/^\p{Ll}/u, (c) => c.toLocaleUpperCase())

// The round play mark of a cover or tile. Where pressing the card plays already (a song, a mix) it is only the mark;
// where the card opens something (an album) it is a button of its own, beside the link and never inside it.
function CoverPlay({ view, plays }: { view: CardDrawn; plays: boolean }) {
  const press = usePress()
  const navigate = useNavigate()
  const p = view.node.props || {}
  const id = p.playId || (p.kind === 'album' ? p.itemId : '')
  if (plays) return <span className="sdui-mh-play" aria-hidden="true"><i><IconPlay /></i></span>
  if ((!id && view.node.action?.type !== 'play') || press.inert) return null
  const label = t('Play {title}', { title: p.title || '' })
  const play = () => {
    if (view.node.action?.type === 'play') { press.act(view.node.action, view); return }
    if (p.playId) { press.act({ type: 'play', item: p.playId }, view); return }
    // A whole album: the music player queues its songs.
    if (id) requestPlay({ item: id, atMs: undefined })
    navigate('/play/now')
  }
  return <button type="button" className="sdui-mh-play" aria-label={label} title={label} onClick={play}><i><IconPlay /></i></button>
}

function QuickTile({ view }: { view: CardDrawn }) {
  const p = view.node.props || {}
  return (
    <div className="sdui-mh-tile">
      <Pressable view={view} className="sdui-mh-link">
        <span className="sdui-mh-art"><Picture image={p.image} kind={p.kind} icon={p.icon} title={p.title} /></span>
        <b className="sdui-clamp" data-part="title" style={clamp(2)}>{p.title}</b>
      </Pressable>
      <CoverPlay view={view} plays={view.node.action?.type === 'play'} />
    </div>
  )
}

// A square cover of a row: the whole card does the card's action, and the play mark lies over the cover's corner.
function HomeCard({ view }: { view: CardDrawn }) {
  const p = view.node.props || {}
  const { text, lines } = view
  const mix = p.kind === 'mix'
  const art = useContext(MixContext).get(view.id)
  const genre = useContext(MusicHomeContext) === 'mixes'
  const name = genre ? capital(p.title || '') : p.title || ''
  // A mix has no address: what pressing it does may come only as its first action.
  // A mix made for the day has a page of its songs; its play mark plays them.
  const daily = /^daily-(\d+)$/.exec(p.itemId || '')?.[1]
  const library = usePage().doc.page.params?.library
  const opens = daily && library ? '/music/daily/' + encodeURIComponent(String(library)) + '/' + daily : ''
  const pressed = opens ? { ...view, node: { ...view.node, action: { type: 'navigate', to: opens } as Action } } : view.node.action ? view : { ...view, node: { ...view.node, action: p.actions?.[0]?.action } }
  const plays = pressed.node.action?.type === 'play' && !opens
  // Who is in a mix: what the server says, else the artist it is named after and those like them.
  const line = text.subtitle || (mix ? p.subtitle || t('{name} and similar artists', { name }) : '')
  return (
    <div className="sdui-mh-card">
      <Pressable view={pressed} className="card square" title={name || undefined} label={mix ? [name, line].filter(Boolean).join(', ') : undefined}>
        <div className="poster">
          {art ? <MixArt art={art} name={name} /> : <Picture image={p.image} kind={p.kind} icon={p.icon} title={p.title} />}
          {view.progress !== undefined && <div className="progress" data-part="progress"><i style={{ width: Math.min(100, view.progress) + '%' }} /></div>}
        </div>
        {/* A mix says its name on its picture already: the line is only for a screen reader. */}
        {text.title && <div className={'title sdui-clamp' + (art ? ' sr-only' : '')} data-part="title" style={clamp(mix ? 1 : lines.title)}>{genre ? capital(text.title) : text.title}</div>}
        {line && <div className="sub sdui-clamp" data-part="subtitle" style={clamp(mix ? 2 : lines.subtitle)}>{line}</div>}
      </Pressable>
      <div className="sdui-mh-over"><CoverPlay view={opens ? view : pressed} plays={plays} /></div>
    </div>
  )
}

// ---------------------------------------------------------------- cards

// A row of music videos on a music library's front page: the server sends their posters for wide cards.
const VideoRowContext = createContext(false)
// A video's wide still. Where there is none, or it is upright, the whole picture over a blurred copy of itself.
function VideoArt({ image, kind, title }: { image: PictureRef; kind?: string; title?: string }) {
  const poster = picture(image)
  const still = stillOf(image.url)
  const wide = still ? picture({ ...image, url: still }) : ''
  const [failed, setFailed] = useState<readonly string[]>([])
  const [upright, setUpright] = useState('')
  const src = [wide, poster].find((u) => u && !failed.includes(u))
  if (!src) return <Picture image={undefined} kind={kind} title={title} />
  const whole = upright === src
  return (
    <>
      {whole && <img className="sdui-mv-fill" src={src} alt="" decoding="async" />}
      <img className={whole ? 'sdui-mv-whole' : undefined} src={src} alt="" loading="lazy" decoding="async" onLoad={(e) => setUpright(e.currentTarget.naturalWidth < e.currentTarget.naturalHeight * 1.5 ? src : '')} onError={() => setFailed((f) => [...f, src])} />
    </>
  )
}

const SHAPE_CLASS: Record<string, string> = { poster: '', landscape: ' wide', square: ' square', circle: ' square sdui-round', chip: '' }

export const CardView = memo(function CardView({ view }: { view: CardDrawn }) {
  const p = view.node.props || {}
  const { libraries } = useHost()
  const { style = '', shape = 'poster' } = p
  const shows = view.shows || []
  const { text, lines } = view
  const badges = shows.includes('badges') ? (p.badges || []).map((b) => <span key={b} className="badge" data-badge={b.toLowerCase()}>{tx(b)}</span>) : []
  // A game's name as the profile prefers it (/me/ui gameTitles), when the card carries the game's other names.
  const [titlePref] = useGameTitlePref()
  const gameName = p.kind === 'game' && p.titles && text.title ? gameTitleParts({ title: text.title, titles: p.titles }, titlePref) : null
  const home = useContext(MusicHomeContext)
  const clip = useContext(VideoRowContext) && !!p.image
  // A poster with its title painted in by the server (`titled`) says it already: the line below keeps its place and its
  // words for a screen reader, unseen. A picture that fails to load gets the title as usual.
  const [failedPoster, setFailedPoster] = useState('')
  if (home && style !== 'person') return home === 'quick' ? <QuickTile view={view} /> : <HomeCard view={view} />
  if (shape === 'chip') {
    return <Pressable view={view} className="chip sdui-chip">{p.icon ? sduiIcon(p.icon) : null}<span className="sdui-clamp" data-part="title" style={clamp(lines.title)}>{text.title}</span></Pressable>
  }
  if (style === 'tile') {
    // A library, a collection: its name over the picture, or over its icon where it has none.
    const libId = /^lib(\d+)$/.exec(p.itemId || '')?.[1]
    const libraryType = libId ? libraries.find((l) => String(l.id) === libId)?.type : undefined
    return (
      <Pressable view={view} className={picture(p.image) ? 'sdui-tile pictured' : 'sdui-tile'}>
        <span className="sdui-tile-art"><Picture image={p.image} kind={p.kind} icon={p.icon} /></span>
        {(text.title || text.count !== undefined) && <span className="sdui-tile-txt">{text.title && <b className="sdui-clamp" data-part="title" style={clamp(lines.title)}>{text.title}</b>}{text.count !== undefined && <span data-part="count" data-value={text.count}>{countWords(libraryType, Number(text.count))}</span>}</span>}
        {view.progress !== undefined && <span className="progress" data-part="progress"><i style={{ width: Math.min(100, view.progress) + '%' }} /></span>}
      </Pressable>
    )
  }
  if (style === 'person') {
    // A person: their picture or initials in a circle, their name, what they are doing, and whether they are about.
    return (
      <Pressable view={view} className="sdui-person">
        <span className="sdui-person-art"><Picture image={p.image} kind="person" icon={p.icon} title={p.title} />{badges.length > 0 && <i className={'sdui-dot ' + dotFor(p.badges![0])} aria-hidden="true" />}</span>
        <span className="sdui-person-text">
          {text.title && <b className="sdui-clamp" data-part="title" style={clamp(lines.title)}>{text.title}</b>}
          {text.subtitle && <span className="sdui-clamp" data-part="subtitle" style={clamp(lines.subtitle)}>{text.subtitle}</span>}
          {badges.length > 0 && <span className="sdui-person-about" data-part="badges">{badges}</span>}
        </span>
      </Pressable>
    )
  }
  const channel = style === 'channel'
  const faced = channel && !p.image && !!(text.title || text.number)
  // A shell may draw a game's picture its own way (WittyPlay's Game pictures: fitted, or in its case); null keeps the picture as sent.
  const gameArt = useContext(GameArtContext)
  const art = gameArt && p.kind === 'game' && p.itemId
    ? gameArt.art({ itemId: p.itemId, console: p.console || '', image: coverOf(p), title: p.title || '' })
    : null
  const more = !!(text.synopsis || text.now || text.next)
  // A face of words stands for the picture: what it says is part of the button's spoken name too.
  const spoken = faced ? [text.number, text.title, view.label].filter((x, n) => x && (n === 2 || !view.label?.includes(x))).join(', ') : undefined
  return (
    <Pressable view={view} label={spoken} className={'card' + (SHAPE_CLASS[shape] ?? '') + (channel ? ' sdui-channel' : '') + (style === 'plate' || style === 'block' || style === 'logo' || style === 'book' ? ' sdui-' + style : '')} title={(gameName ? gameTitleLabel({ title: text.title, titles: p.titles }, titlePref) : p.title) || undefined}>
      {text.rank && <span className="sdui-rank" aria-hidden="true" data-part="rank">{text.rank}</span>}
      <div className="poster">
        {clip ? <VideoArt image={p.image!} kind={p.kind} title={p.title} /> : art ?? (p.form && FORMS[p.form]
          ? <GameForm name={p.form} colour={p.formColour}><Picture image={p.image} kind={p.kind} icon={p.icon} title={gameName?.main || p.title} /></GameForm>
          : faced
          // A channel with no picture of what is on says who it is in words: never an empty box. What is on is below.
          ? <span className="sdui-ch-face" aria-hidden="true">{text.number && <small>{text.number}</small>}<b className="sdui-clamp" style={clamp(3)}>{text.title}</b></span>
          : <Picture image={p.image} kind={p.kind} icon={p.icon} onFail={setFailedPoster} contain={p.image?.kind === 'logo'} whole={shape === 'landscape'} title={channel ? undefined : gameName?.main || p.title} />)}
        {badges.length > 0 && <span className="sdui-badges" data-part="badges">{badges}</span>}
        {text.unwatched && <span className="badge count" aria-hidden="true" data-part="unwatched">{text.unwatched}</span>}
        {text.count && <span className="badge count" aria-hidden="true" data-part="count" data-value={text.count}>{text.count}</span>}
        {shows.includes('watched') && <span className="badge seen" aria-hidden="true" data-part="watched"><IconCheck /></span>}
        {p.playId && <div className="play"><span><IconPlay /></span></div>}
        {view.progress !== undefined && <div className="progress" data-part="progress"><i style={{ width: Math.min(100, view.progress) + '%' }} /></div>}
      </div>
      {/* A long name gets a second line: names that begin alike are told apart by their ends. */}
      {(text.title || text.number) && (
        <div className={'title sdui-clamp' + (faced ? ' sr-only' : '')} style={clamp(lines.title && (text.title?.length ?? 0) > 22 ? Math.max(2, lines.title) : lines.title)} lang={gameName ? titleLang(gameName.main) : undefined}>
          {text.number && <span className="sdui-ch-no" data-part="number">{text.number}</span>}{text.title && <span data-part="title" style={(p as { titled?: boolean }).titled && !clip && picture(p.image) && failedPoster !== picture(p.image) && !art && !p.form && !faced ? { opacity: 0 } : undefined}>{gameName ? gameName.main : text.title}</span>}
        </div>
      )}
      {gameName?.sub && <div className="sub game-title-sub" lang={titleLang(gameName.sub)}>{gameName.sub}</div>}
      {/* What is left stands with the line under the name, so a television can show both as one. */}
      {(text.subtitle || (text.remaining && !more)) && (
        <div className="sdui-subline">
          {text.subtitle && <div className="sub sdui-clamp" data-part="subtitle" style={clamp(lines.subtitle)}>{text.subtitle}</div>}
          {!more && text.remaining && <div className="sub sdui-remaining" data-part="remaining">{text.remaining}</div>}
        </div>
      )}
      {text.synopsis && <div className="sub sdui-clamp" data-part="synopsis" style={clamp(lines.synopsis)}>{text.synopsis}</div>}
      {text.now && <div className="sub sdui-clamp" data-part="now" style={clamp(lines.now)}>{text.now}</div>}
      {text.next && <div className="sub sdui-clamp" data-part="next" style={clamp(lines.next)}>{text.next}</div>}
      {more && text.remaining && <div className="sub sdui-remaining" data-part="remaining">{text.remaining}</div>}
    </Pressable>
  )
})

// The grey cards of a section that is waiting: as many as the layout step says, or while a page of more items comes, a few.
function Placeholders({ view, count }: { view: CollectionView; count?: number }) {
  const page = usePage()
  const n = count ?? view.placeholders ?? placeholders(page.layout, view.cardWidth || 0)
  const shape = view.node.props?.card?.shape || ''
  return <>{Array.from({ length: n }, (_, i) => <div key={i} className={'card sdui-ph' + (SHAPE_CLASS[shape] ?? '') + (page.reducedMotion ? ' still' : '')} aria-hidden="true"><div className="poster"><i className="skel" /></div></div>)}</>
}

// ---------------------------------------------------------------- sections that hold cards

// Asks for more when the marker comes within a screen of being seen.
// more: the section has items already and this is its next page, not its first.
function Near({ onNear, margin = '100%', horizontal, root, more }: { onNear: () => void; margin?: string; horizontal?: boolean; root?: React.RefObject<HTMLElement | null>; more?: boolean }) {
  const mark = useRef<HTMLSpanElement | null>(null)
  const fn = useRef(onNear)
  fn.current = onNear
  useEffect(() => {
    const el = mark.current
    if (!el || typeof IntersectionObserver === 'undefined') return
    const io = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) fn.current() }, { root: root?.current || null, rootMargin: horizontal ? `0px ${margin} 0px ${margin}` : `${margin} 0px ${margin} 0px` })
    io.observe(el)
    return () => io.disconnect()
  }, [margin, horizontal, root])
  return <span ref={mark} className="sdui-near" data-part={more ? 'more' : undefined} aria-hidden="true" />
}

function cardVars(view: View, pt: number): CSSProperties {
  const w = view.cardWidth || 0
  if (!w) return {}
  return { '--card-w': px(w, pt), '--card-wide-w': px(w, pt), '--sdui-card-ar': view.cardHeight ? `${w} / ${view.cardHeight}` : undefined } as CSSProperties
}

type Titled = { headingStyle?: GridProps['headingStyle']; emptyHint?: string; emptyAction?: LabelledAction }

function Heading({ view, id, all }: { view: View; id: string; all?: { route: string; label: string } }) {
  const { title, subtitle } = view.text
  const ask = useContext(GreetingButtons)
  const mine = ask?.at === view.id ? ask.buttons : []
  if (!title && !all && !mine.length) return null
  const style = (view.node.props as Titled | undefined)?.headingStyle
  return (
    <div className="hub-head" data-sdui-head data-heading={style === 'band' || style === 'underline' ? style : undefined}>
      <div className="sdui-head-text">{title && <h2 id={id} className="sdui-clamp" data-part="title" style={clamp(view.lines.title)}>{title}</h2>}{subtitle && <p className="muted" data-part="subtitle">{subtitle}</p>}</div>
      {all && <Link to={all.route} data-part="seeAll" aria-label={title ? t('{label}: {title}', { label: all.label, title }) : all.label}>{all.label} <IconRight /></Link>}
      {mine.length > 0 && <ActionButtons buttons={mine} view={view} className="sdui-head-buttons" />}
    </div>
  )
}

function StateLine({ view }: { view: View }) {
  const page = usePage()
  if (view.state === 'empty') {
    // What the server says: the message, a line of advice, and one button that runs an ordinary action.
    const { emptyHint, emptyAction: go } = (view.node.props || {}) as Titled
    const hint = tx(emptyHint)
    return (
      <div className="sdui-empty sdui-empty-state">
        {/* Drawn only where this is all the page has to show (sdui.css): the state's mark. */}
        <span className="empty-ic sdui-empty-ic" aria-hidden="true">{(view.node as { source?: { type?: string } }).source?.type === 'notices' ? <IconBell /> : <IconInfo />}</span>
        {/* A section that sends no words of its own gets this app's; they aren't the page's (no data-part). */}
        {view.text.empty ? <p className="sdui-empty-text" data-part="empty">{view.text.empty}</p> : <p className="sdui-empty-text">{t('Nothing here yet.')}</p>}
        {hint && <p className="muted sdui-empty-hint">{hint}</p>}
        {go && <button type="button" className="btn primary sm" disabled={page.inert} onClick={() => !page.inert && page.act(go.action, view)}>{tx(go.label)}</button>}
      </div>
    )
  }
  if (view.state === 'error' || page.failed(view.id)) {
    return <p className="sdui-error" role="alert"><span>{t('Couldn’t load this')}</span> <button type="button" className="btn sm" onClick={() => page.more(view.id, undefined, false, true)} disabled={page.busy(view.id)}>{t('Try again')}</button></p>
  }
  return null
}

const loading = (view: View, busy: boolean) => view.state === 'deferred' || (busy && view.children.length === 0)

// The card that ends a shelf: the same size as its cards, so the row keeps its rhythm, and a link to the whole list.
function SeeAllCard({ to, label, title, wide }: { to: string; label: string; title?: string; wide?: boolean }) {
  return (
    <Link to={to} data-part="seeAllCard" className={'card sdui-seeall' + (wide ? ' wide' : '')} aria-label={title ? t('{label}: {title}', { label, title }) : label}>
      <div className="poster"><span className="sdui-seeall-in"><IconRight size={28} /><b>{label}</b></span></div>
    </Link>
  )
}

function ShelfView({ view, depth }: { view: ViewOf<'Shelf' | 'Carousel'>; depth: number }) {
  const page = usePage()
  const p: ComponentProps['Shelf'] = view.node.props || {}
  const sent = cardsOf(view)
  const library = page.doc.page.id.startsWith('library-music')
  const home = library && MUSIC_HOME.includes(view.node.id) ? view.node.id : ''
  // The front page shows each artist once, and albums to come back to that the rows above don't show already.
  const cards = home === 'your-artists' ? eachArtistOnce(sent) : home === 'rediscover' ? notAbove(sent, page.doc.root) : sent
  const videos = library && VIDEO_ROWS.includes(view.node.id)
  const row = useRef<HTMLDivElement | null>(null)
  const prev = useRef<HTMLButtonElement | null>(null)
  const next = useRef<HTMLButtonElement | null>(null)
  const id = 'sdui-h-' + view.id
  const waiting = loading(view, page.busy(view.id))
  const failed = view.state === 'error' || page.failed(view.id)
  // Whether the whole row is in sight, with nothing to scroll to.
  const [fits, setFits] = useState(false)
  useEffect(() => {
    const el = row.current
    if (!el) return
    let frame = 0
    const update = () => {
      frame = 0
      setFits(el.scrollWidth <= el.clientWidth + 8)
      if (prev.current) prev.current.hidden = el.scrollLeft < 8
      if (next.current) next.current.hidden = el.scrollLeft + el.clientWidth >= el.scrollWidth - 8
    }
    const later = () => { if (!frame) frame = requestAnimationFrame(update) }
    update()
    el.addEventListener('scroll', later, { passive: true })
    const size = new ResizeObserver(later)
    size.observe(el)
    return () => { el.removeEventListener('scroll', later); size.disconnect(); cancelAnimationFrame(frame) }
  }, [view.children.length])
  const by = (dir: number) => { const el = row.current; if (el) el.scrollBy({ left: dir * el.clientWidth * 0.8, behavior: page.reducedMotion ? 'auto' : 'smooth' }) }
  const chips = view.cardStyle === 'chip'
  // See all is in the row's heading, or is its last card, as the page says: the end of the row says there is more.
  const all = p.seeAll?.route.startsWith('/') ? { route: p.seeAll.route, label: tx(p.seeAll.label) } : undefined
  const wideCards = p.card?.shape === 'landscape'
  // focusGrow: the focused card is the large one and the rest stay small; detail: its title, line and actions under the row.
  const grow = p.focusGrow === true && !chips
  const detail = p.detail === true && !chips
  // A games row whose cards say their console gets a bar of its consoles over it (All first): choosing one narrows the row.
  const consoles = grow ? consolesOf(cards.map((c) => c.node)) : []
  const [onlyConsole, setOnlyConsole] = useState('')
  const shown = onlyConsole && consoles.some((c) => c.name === onlyConsole) ? cards.filter((c) => c.node.props?.console === onlyConsole) : cards
  const [focusId, setFocusId] = useState('')
  const focused = focusedOf(shown, focusId)
  // The chosen card (drawn larger, or shown in the details) is the one the focus is on: arrows, a remote or a pad move it. A
  // pointer only points: a click chooses, and a second click, a double-click or Enter opens (ui/pointerChoose.ts). Choosing on
  // hover made Recent impossible to click into: crossing cards changed the details and moved the layout under the pointer.
  const focusedRef = useRef<string | undefined>(undefined)
  focusedRef.current = focused?.id
  // Made once: it keeps which card was pressed from the press to the click, across the render the focus causes in between.
  const [chooser] = useState(() => pointerChooser(() => focusedRef.current, setFocusId))
  // A shell may lay a growing row out as a grid or a list (WittyPlay's layout choice); up and down then move between its lines.
  const chosenLayout = useContext(RowLayoutContext)
  const laid = grow ? chosenLayout : 'shelf'
  const lines = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (laid === 'shelf' || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') || e.altKey || e.ctrlKey || e.metaKey) return
    const to = cardToward(e.currentTarget, document.activeElement as HTMLElement | null, e.key === 'ArrowUp' ? -1 : 1)
    if (to) { e.preventDefault(); e.stopPropagation(); to.focus(); to.scrollIntoView?.({ block: 'nearest' }) }
  }
  const mixes = useMemo(() => mixArt(home, cards), [home, cards])
  if (home === 'quick') {
    return (
      <section className="hub sdui-shelf sdui-mh sdui-mh-quick" {...drawn(view)} style={scopeStyle(view.node)} data-sdui-section={depth === 1 ? view.id : undefined} aria-busy={waiting || undefined}>
        <Heading view={view} id={id} />
        {view.state === 'deferred' && !failed && <Near onNear={() => page.more(view.id)} />}
        {failed || view.state === 'empty' ? <StateLine view={view} /> : (
          <MusicHomeContext.Provider value={home}>
            <div className="sdui-mh-grid" role="list" data-nav-group aria-label={view.label || undefined}>
              {waiting ? Array.from({ length: QUICK_TILES }, (_, i) => <div key={i} className="sdui-mh-tile sdui-ph" aria-hidden="true"><i className="skel" /></div>)
                : cards.slice(0, QUICK_TILES).map((c) => <div role="listitem" key={c.id} className="sdui-item"><CardView view={c} /></div>)}
            </div>
          </MusicHomeContext.Provider>
        )}
      </section>
    )
  }
  return (
    <MusicHomeContext.Provider value={home}>
    <MixContext.Provider value={mixes}>
    <VideoRowContext.Provider value={videos}>
    <section className={'hub sdui-shelf' + (home ? ' sdui-mh sdui-mh-' + home : '') + (grow ? ' focus-grow layout-' + laid : '') + (grow && detail ? ' has-detail' : '') + (detail && !grow && shown.length === 1 && !view.hasMore ? ' one-detail' : '') + (view.type === 'Carousel' ? ' sdui-carousel' : '') + (p.focusGrow === true ? ' sdui-focusgrow' : '') + (p.numbered ? ' numbered' : '')} {...drawn(view)} style={{ ...cardVars(view, page.pt), '--peek': view.peek || 0, ...scopeStyle(view.node) } as CSSProperties} data-sdui-section={depth === 1 ? view.id : undefined} aria-busy={waiting || undefined}>
      {/* A genre's shelf that already shows every title of it has nothing more behind "See all". */}
      <Heading view={view} id={id} all={p.seeAllCard || (fits && !view.hasMore && !!p.total && p.total <= cards.length && all?.route.includes('genre=')) ? undefined : all} />
      {view.state === 'deferred' && !failed && <Near onNear={() => page.more(view.id)} />}
      {consoles.length > 0 && !waiting && !failed && <ConsoleBar consoles={consoles} total={cards.length} value={onlyConsole} onChange={(c) => { setOnlyConsole(c); setFocusId('') }} label={t('{name}: consoles', { name: view.text.title || t('Games') })} />}
      {failed || view.state === 'empty' ? <StateLine view={view} /> : (
        <div className="row-wrap">
          <button ref={prev} type="button" className="row-arrow prev" tabIndex={-1} aria-hidden="true" aria-label={t('Back in this row')} title={t('Back in this row')} onClick={() => by(-1)} hidden><IconLeft /></button>
          <div className={'row' + (chips ? ' sdui-chips' : '')} ref={row} data-nav-group role="list" onKeyDown={lines} aria-label={view.label || undefined}>
            {waiting ? <Placeholders view={view} /> : shown.map((c, i) => <div role="listitem" key={c.id} {...placeIn(i, shown.length, onlyConsole || cards.length < sent.length ? 0 : p.total)} className={'sdui-item' + (grow && c.id === focused?.id ? ' grown' : '')} onFocus={grow || detail ? () => setFocusId(c.id) : undefined} {...(grow || detail ? chooser(c.id) : {})} aria-current={(grow || detail) && c.id === focused?.id ? 'true' : undefined}><CardView view={c} /></div>)}
            {view.hasMore && !waiting && <Near more horizontal root={row} onNear={() => page.more(view.id)} />}
            {page.busy(view.id) && !waiting && <Placeholders view={view} count={2} />}
            {p.seeAllCard && all && cards.length > 0 && !waiting && !view.hasMore && <div role="listitem" className="sdui-item"><SeeAllCard to={all.route} label={all.label} title={view.text.title} wide={wideCards} /></div>}
          </div>
          <button ref={next} type="button" className="row-arrow next" tabIndex={-1} aria-hidden="true" aria-label={t('More in this row')} title={t('More in this row')} onClick={() => by(1)} hidden><IconRight /></button>
        </div>
      )}
      {detail && focused && !waiting && !failed && <ShelfDetail view={focused} parent={view} />}
    </section>
    </VideoRowContext.Provider>
    </MixContext.Provider>
    </MusicHomeContext.Provider>
  )
}

// The card a line up (-1) or down (1) from the focused one in a wrapped row: the nearest by its middle, or none at the edge.
function cardToward(row: HTMLElement, at: HTMLElement | null, dir: -1 | 1): HTMLElement | null {
  if (!at || !row.contains(at)) return null
  const here = at.getBoundingClientRect()
  const mid = here.left + here.width / 2
  let best: HTMLElement | null = null, bestScore = Infinity
  for (const c of Array.from(row.querySelectorAll<HTMLElement>('.card'))) {
    if (c === at) continue
    const r = c.getBoundingClientRect()
    const dy = dir < 0 ? here.top - r.bottom : r.top - here.bottom
    if (dy < -4) continue
    const score = dy * 4 + Math.abs(r.left + r.width / 2 - mid)
    if (score < bestScore) { best = c; bestScore = score }
  }
  return best
}

// The consoles of a games row as a row of chips (a toolbar of toggle buttons: arrows, a remote and a pad reach each one, and a click,
// Enter or A chooses). It scrolls sideways on a narrow screen, with arrows to page it where a pointer is.
function ConsoleBar({ consoles, total, value, onChange, label }: { consoles: { name: string; count: number }[]; total: number; value: string; onChange: (c: string) => void; label: string }) {
  const bar = useRef<HTMLDivElement | null>(null)
  const page = usePage()
  const by = (dir: number) => { const el = bar.current; if (el) el.scrollBy({ left: dir * el.clientWidth * 0.7, behavior: page.reducedMotion ? 'auto' : 'smooth' }) }
  // Between the tabs and the row, for the arrows of a keyboard, a remote or a pad: down from the tabs comes here, down from here goes to
  // the row, up from the row comes back, and left and right move along the chips. Read before the page's own arrows (capture).
  useEffect(() => {
    const own = bar.current
    const section = own?.closest('section')
    if (!own || !section) return
    const keys = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return
      const at = document.activeElement as HTMLElement | null
      if (!at) return
      const chips = Array.from(own.querySelectorAll<HTMLElement>('.sdui-console-chip'))
      const chosen = () => own.querySelector<HTMLElement>('.sdui-console-chip.on') || chips[0]
      const go = (el: HTMLElement | null | undefined) => { if (!el) return; e.preventDefault(); e.stopPropagation(); el.focus(); el.scrollIntoView?.({ block: 'nearest', inline: 'nearest' }) }
      const inBar = own.contains(at)
      if (inBar) {
        const i = chips.indexOf(at)
        if (e.key === 'ArrowRight') go(chips[i + 1] || at)
        else if (e.key === 'ArrowLeft') go(chips[i - 1] || at)
        else if (e.key === 'ArrowDown') go(section.querySelector<HTMLElement>('.row .sdui-item.grown .card, .row .card'))
        else if (e.key === 'ArrowUp') go(page.doc && document.querySelector<HTMLElement>('[role=tab][aria-selected=true]'))
        return
      }
      const rowEl = section.querySelector<HTMLElement>('.row')
      if (e.key === 'ArrowUp' && rowEl?.contains(at) && !cardToward(rowEl, at, -1)) go(chosen())
      else if (e.key === 'ArrowDown' && at.getAttribute('role') === 'tab' && at.getAttribute('aria-selected') === 'true' && section.isConnected && section.getClientRects().length) go(chosen())
    }
    window.addEventListener('keydown', keys, true)
    return () => window.removeEventListener('keydown', keys, true)
  }, [page.doc])
  const chip = (name: string, text: string, count: number) => (
    <button key={name || 'all'} type="button" className={'sdui-console-chip' + (value === name ? ' on' : '')} aria-pressed={value === name} onClick={() => onChange(name)}>
      <span>{text}</span><span className="sdui-console-count" aria-label={tn('{count} game', '{count} games', count)}>{count}</span>
    </button>
  )
  return (
    <div className="sdui-console-bar">
      <button type="button" className="sdui-console-arrow prev" tabIndex={-1} aria-hidden="true" aria-label={t('Previous console')} title={t('Previous console')} onClick={() => by(-1)}><IconLeft /></button>
      <div className="sdui-console-chips" ref={bar} role="toolbar" aria-label={label} data-nav-group>
        {chip('', t('All'), total)}
        {consoles.map((c) => chip(c.name, c.name, c.count))}
      </div>
      <button type="button" className="sdui-console-arrow next" tabIndex={-1} aria-hidden="true" aria-label={t('Next console')} title={t('Next console')} onClick={() => by(1)}><IconRight /></button>
    </div>
  )
}

// An item's own actions (a room's Start game, Invite and Leave) as buttons under it, with their keys: beside the item, not inside it, so
// a button is never inside a button. A Shelf with a detail panel shows them there instead.
const ItemActions = memo(function ItemActions({ view }: { view: ViewOf<'Card' | 'ListItem'> }) {
  const buttons = buttonsOf(view.node.props?.actions)
  if (!buttons.length) return null
  // A song in a list keeps its row short: its heart, and the rest behind More.
  if (view.node.type === 'ListItem' && buttons.length > 1 && (view.node.props as { kind?: string }).kind === 'track') return <SongActions buttons={buttons} view={view} />
  return <ActionButtons buttons={buttons} view={view} className="sdui-item-actions" />
})

function SongActions({ buttons, view }: { buttons: ActionButton[]; view: View }) {
  const page = usePage()
  const title = (view.node.props as { title?: string }).title || ''
  const heart = buttons.find((b) => b.id === 'like')
  const rest: MenuEntry[] = buttons.filter((b) => b !== heart).map((b) => ({ key: b.id, label: b.label, icon: sduiIcon(b.icon), onSelect: () => { if (!page.inert) page.act(b.action, view) } }))
  return (
    <div className="sdui-item-actions is-song">
      {heart && <button type="button" className={'btn icon sm heart' + (heart.action.op === 'song.unlike' ? ' on' : '')} aria-label={`${heart.label}: ${title}`} title={heart.label} onClick={() => { if (!page.inert) page.act(heart.action, view) }}>{sduiIcon('heart')}</button>}
      <Menu label={t('More for {title}', { title })} items={rest} trigger={(props) => <button type="button" className="btn icon sm" aria-label={t('More for {title}', { title })} title={t('More')} {...props}><IconMore /></button>} />
    </div>
  )
}

// The panel under a row whose focused card is bound to it: its title large, its line, and its actions as buttons with their key.
function ShelfDetail({ view, parent }: { view: CardDrawn; parent: View }) {
  const text = view.text
  // An item with no actions of its own is opened by the card's action: shown as A.
  // With none marked primary, the A button is (Resume, Play): what the accent says "do this next" of.
  const sent = buttonsOf(view.node.props?.actions)
  const lead = sent.some((b) => b.primary) ? -1 : Math.max(0, sent.findIndex((b) => b.glyph === 'a'))
  const own = sent.map((b, i) => (i === lead ? { ...b, primary: true } : b))
  const buttons: ActionButton[] = own.length ? own : view.node.action ? [{ id: 'open', label: t('Open'), glyph: 'a', primary: true, action: view.node.action }] : []
  // A game's card brings its bio, when the shell draws one (WittyPlay: logo, console, maker, rating, pictures and achievements).
  const p = view.node.props || {}
  const game = p.kind === 'game' ? p.itemId || '' : ''
  // The shell's own part for a game (WittyPlay: how this game's picture is drawn): one more button at the end of the row.
  const gameArt = useContext(GameArtContext)
  const extra = game && gameArt?.detail ? gameArt.detail({ itemId: game, console: p.console || '', image: picture(p.image), title: text.title || '' }) : null
  const cover = game && gameArt?.cover ? gameArt.cover({ itemId: game, console: p.console || '', image: picture(p.image), title: text.title || '' }) : null
  const bio = game && gameArt?.bio ? gameArt.bio : null
  const actions = buttons.length > 0 && <ActionButtons buttons={buttons} view={parent} className="sdui-detail-actions" />
  const title = (
    <>
      <b className="sdui-detail-title">{text.title}</b>
      {text.subtitle && <span className="sdui-detail-line">{text.subtitle}</span>}
    </>
  )
  const buttonRow = extra ? <div className="sdui-detail-actrow" data-nav-group>{actions}{extra}</div> : actions
  const head = <>{title}{buttonRow}</>
  return (
    <div className={'sdui-detail' + (bio ? ' has-bio' : '')} data-echo aria-live="polite" data-for={view.id}>
      {bio ? bio({ itemId: game, console: p.console || '', image: picture(p.image), title: text.title || '', top: cover, actions: buttonRow, children: title }) : head}
    </div>
  )
}

function GridView({ view, depth }: { view: ViewOf<'Grid'>; depth: number }) {
  const page = usePage()
  const box = useRef<HTMLDivElement | null>(null)
  const sent = view.node.props?.columns || 0
  const [cols, setCols] = useState(sent)
  const id = 'sdui-h-' + view.id
  const width = view.cardWidth || 0
  // The count for the window as it is now: the one sent is for the viewport sent.
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const work = () => {
      const n = gridColumns(page.layout, width, el.clientWidth / page.pt, sent)
      setCols(n)
      page.columns(view.id, n)
    }
    work()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(work)
    ro.observe(el)
    return () => ro.disconnect()
  }, [width, sent, page.layout, page.pt, view.id]) // eslint-disable-line react-hooks/exhaustive-deps
  const waiting = loading(view, page.busy(view.id))
  const failed = view.state === 'error' || page.failed(view.id)
  const from = jumpedOf(view.node)
  const gap = px(cardGap(page.layout), page.pt)
  // The profile chose to see this grid as a list (kept with the page's personal changes): rows, the same cards in order.
  const asList = view.node.props?.view === 'list'
  const cards = cardsOf(view)
  const shown = useNearCards(box, cards.map((c) => c.id), cols, !waiting && !failed)
  // Where titles can be chosen, the store is told what the grid holds.
  const pick = useContext(PickContext)
  const total = view.node.props?.total || 0
  const held = cards.map((c) => c.id).join()
  useEffect(() => {
    if (pick) pick.show(cards.flatMap((c) => pickedOf(c.node.props) ?? []), total)
  }, [pick, held, total]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => pick?.show([], 0), [pick])
  return (
    <section id={'sdui-in-' + view.id} className="sdui-grid-section" {...drawn(view)} data-columns={cols || undefined} style={{ ...cardVars(view, page.pt), ...scopeStyle(view.node) }} data-sdui-section={depth === 1 ? view.id : undefined} aria-busy={waiting || undefined}>
      <Heading view={view} id={id} />
      {view.state === 'deferred' && !failed && <Near onNear={() => page.more(view.id)} />}
      {/* Jumped into at a letter: the titles before are asked for when wanted. */}
      {from && !waiting && <button type="button" className="btn sm" data-button="" disabled={page.busy(view.id)} onClick={() => page.more(view.id, itemsAt(from.url, { cursor: Math.max(0, from.at - from.step) }))}>{t('Show earlier titles')}</button>}
      {failed || view.state === 'empty' ? <StateLine view={view} /> : (
        <div ref={box} className={'grid sdui-grid' + (view.cardStyle === 'tile' ? ' sdui-tiles' : '') + (asList ? ' as-list' : '') + (shown ? ' near' : cards.length > 120 ? ' long' : '')} role="list" aria-label={view.label || undefined}
          data-nav-group data-cols={cols} style={{ gridTemplateColumns: asList ? undefined : `repeat(${Math.max(1, cols || 1)}, minmax(0, 1fr))`, gap }}>
          {waiting ? <Placeholders view={view} count={Math.max(cols, view.placeholders ?? cols)} /> : (shown?.parts || [{ from: 0, to: cards.length }]).flatMap((part) => (part.gap === undefined
            ? cards.slice(part.from, part.to).map((c, k) => {
              const props = { role: 'listitem', 'data-at': part.from + k, ...placeIn(part.from + k, shown ? 0 : cards.length, view.node.props?.total || cards.length), className: 'sdui-item' }
              const inside = <><CardView view={c} /><ItemActions view={c} /></>
              const one = pick && pickedOf(c.node.props)
              return one ? <PickCell key={c.id} store={pick} one={one} {...props}>{inside}</PickCell> : <div key={c.id} {...props}>{inside}</div>
            })
            : [<div key={'far' + part.from} aria-hidden="true" style={{ gridColumn: '1 / -1', blockSize: part.gap }} />]))}
          {page.busy(view.id) && !waiting && <Placeholders view={view} count={cols || 1} />}
        </div>
      )}
      {view.hasMore && !waiting && !failed && <Near more onNear={() => page.more(view.id)} />}
    </section>
  )
}

// ---------------------------------------------------------------- spotlight

// A QR code for a link, for a phone to scan: black on white whatever the theme, takes no focus, and on a desktop the address is
// shown under it as text. A route is made absolute with the server's own address first.
function QrView({ view }: { view: ViewOf<'QR'> }) {
  const page = usePage()
  const { value = '', isRoute, size = 'm' } = view.node.props || {}
  if (!value) return null
  const address = isRoute ? origin().replace(/\/+$/, '') + value : value
  const side = { s: 112, m: 160, l: 224 }[size]
  return (
    <figure className="sdui-qr" data-sdui-section={view.id} style={{ '--qr-size': px(side, page.pt), ...scopeStyle(view.node) } as CSSProperties} {...drawn(view)}>
      <QrCode text={address} label={view.label} />
      {view.text.title && <figcaption data-part="title">{view.text.title}</figcaption>}
      {!page.touch && !page.tv && <code className="sdui-qr-address">{address}</code>}
    </figure>
  )
}

// What a title is known by, in one line: its year, length, rating and so on.
// detail: a title's own page, where the app draws the genres as links under the header (app/screens/DetailExtras.tsx): the
// server sends them once, in this line (the other apps need them there), so here the line leaves that fact out.
function Facts({ facts: all, detail }: { facts: Fact[] | undefined; detail?: boolean }) {
  const facts = detail ? all?.filter((f) => f.id !== 'genres') : all
  if (!facts?.length) return null
  return (
    <div className="meta" data-part="facts">
      {facts.map((f) => (f.id === 'contentRating' ? <span key={f.id} className="pill">{f.value}</span> : f.id === 'rating' ? <span key={f.id} className="star"><IconStar /> {f.value}</span> : <span key={f.id}>{f.value}</span>))}
    </div>
  )
}

export function ActionButtons({ buttons, view, className }: { buttons: ActionButton[]; view: View; className?: string }) {
  const page = usePage()
  const drawGlyph = useGlyph()
  return (
    <div className={className || 'actions'}>
      {buttons.map((b) => {
        const step = plan(b.action, { externalLinks: page.layout.externalLinks })
        const cls = 'btn' + (b.primary ? ' primary' : '')
        const glyph = b.glyph && (drawGlyph ? <i className={'sdui-glyph drawn g-' + b.glyph} aria-hidden="true">{drawGlyph(b.glyph)}</i> : <i className={'sdui-glyph g-' + b.glyph} aria-hidden="true">{b.glyph.toUpperCase()}</i>)
        const body = <>{glyph || sduiIcon(b.icon)} <span>{b.label}</span></>
        if (step.do === 'nothing') return null
        if (step.do === 'go' && !page.inert) return <Link key={b.id} className={cls} to={step.to} title={b.icon ? b.label : undefined} data-button={b.primary ? 'main' : ''} data-tv-first={b.primary || undefined}>{body}</Link>
        return <button key={b.id} type="button" className={cls} data-icon={b.icon || undefined} title={b.icon ? b.label : undefined} data-button={b.primary ? 'main' : ''} data-tv-first={b.primary || undefined} onClick={() => !page.inert && page.act(b.action, view)}>{body}</button>
      })}
    </div>
  )
}

function HeroView({ view }: { view: ViewOf<'Hero'> }) {
  const page = usePage()
  const { size, style, autoAdvanceSec: seconds = 0 } = view.node.props || {}
  const slides = cardsOf(view)
  const ask = useContext(GreetingButtons)
  const [i, setI] = useState(0)
  const [paused, setPaused] = useState(() => page.reducedMotion || seconds <= 0)
  const [hold, setHold] = useState(false)
  const box = useRef<HTMLDivElement | null>(null)
  const [seen, setSeen] = useState(true)
  useEffect(() => {
    const el = box.current
    if (!el || typeof IntersectionObserver === 'undefined') return
    const io = new IntersectionObserver((e) => setSeen(e[e.length - 1].isIntersecting))
    io.observe(el)
    return () => io.disconnect()
  }, [])
  // It never moves by itself with reduced motion, while a button of its has focus or the
  // pointer is over it, or off screen.
  useEffect(() => {
    if (slides.length < 2 || paused || hold || !seen || seconds <= 0 || page.reducedMotion || page.inert) return
    const t = setInterval(() => setI((x) => (x + 1) % slides.length), seconds * 1000)
    return () => clearInterval(t)
  }, [slides.length, paused, hold, seen, seconds, page.reducedMotion, page.inert])
  const at = Math.min(i, slides.length - 1)
  const slide = slides[at]
  if (!slide) return view.state === 'deferred' ? <div className="hero sdui-hero skel-hero" aria-hidden="true"><div className="shade" /></div> : null
  const p = slide.node.props || {}
  const n = slides.length
  const near = (k: number) => k === at || k === (at + 1) % n || k === (at + n - 1) % n
  const logo = picture(p.logo)
  const step = (d: number) => setI((x) => (x + d + n) % n)
  // A sliver of the next title at the trailing edge, where the page asks for it: there is more to turn to.
  const peek = view.peek && n > 1 ? view.peek : 0
  const upNext = slides[(at + 1) % n]
  return (
    <div ref={box} {...drawn(view)} {...stop(view)} className={'hero sdui-hero' + (style === 'banner' ? ' banner' : '') + (page.reducedMotion ? ' cut' : '') + (picture(p.image) ? '' : ' bare') + (peek ? ' peek' : '')} role="region" aria-label={view.label} data-advance={seconds || undefined}
      style={{ '--hero-ar': size ? `${Math.round(size.width * (1 + peek))} / ${size.height}` : undefined, '--slide-ar': size ? `${size.width} / ${size.height}` : undefined, '--hero-peek': peek || undefined, ...scopeStyle(view.node) } as CSSProperties}
      onMouseEnter={() => setHold(true)} onMouseLeave={() => setHold(false)} onFocus={() => setHold(true)} onBlur={() => setHold(false)} data-sdui-hero-step>
      {slides.map((s, k) => {
        const src = near(k) ? wide(s.node.props?.image) : ''
        return <div key={s.id} className="bg" data-slide={k === at ? 'now' : undefined} style={{ backgroundImage: src ? `url("${src}")` : undefined, opacity: k === at ? 1 : 0 }} />
      })}
      {peek > 0 && <button type="button" className="sdui-hero-next" tabIndex={-1} aria-hidden="true" aria-label={t('Next')} title={t('Next')} data-nav-skip onClick={() => step(1)} style={{ backgroundImage: upNext.node.props?.image ? `url("${wide(upNext.node.props.image)}")` : undefined }} />}
      <div className="shade" />
      <div className="info" {...drawn(slide)} role="group" aria-label={slide.label} aria-live={hold ? undefined : 'polite'}>
        {/* The page has its own main heading: a title on show is one below it. */}
        {logo ? <h1 aria-level={2} className="sdui-logo" data-part="title"><img src={logo} alt={slide.text.title || ''} /></h1> : <h1 aria-level={2} className="sdui-clamp" data-part="title" style={clamp(slide.lines.title)}>{slide.text.title}</h1>}
        <Facts facts={p.facts} />
        {slide.text.synopsis && <p className="sdui-clamp" data-part="synopsis" style={clamp(slide.lines.synopsis)}>{slide.text.synopsis}</p>}
        <ActionButtons buttons={ask?.at === view.id ? [...buttonsOf(p.actions), ...ask.buttons] : buttonsOf(p.actions)} view={slide} />
      </div>
      {n > 1 && (
        <>
          {/* No drawn arrows, as in the apps: the dots, the arrow keys and a swipe turn it. Previous and Next are for a
              screen reader and the keyboard, and show only while they have focus. */}
          {!page.tv && <>
            <button type="button" className="btn sm sdui-hero-step prev" data-nav-skip onClick={() => step(-1)}>{t('Previous title')}</button>
            <button type="button" className="btn sm sdui-hero-step next" data-nav-skip onClick={() => step(1)}>{t('Next title')}</button>
          </>}
          <div className="dots">
            {seconds > 0 && !page.reducedMotion && <button type="button" className="hero-pause" data-nav-skip={page.tv || undefined} aria-label={paused ? t('Start turning the featured titles') : t('Stop turning the featured titles')} title={paused ? t('Play') : t('Pause')} onClick={() => setPaused((x) => !x)}>{paused ? <IconPlay /> : <IconPause />}</button>}
            {slides.map((s, k) => <button key={s.id} type="button" data-nav-skip={page.tv || undefined} data-sdui-slide={k} aria-label={t('Show featured title {number}', { number: k + 1 })} aria-current={k === at || undefined} className={k === at ? 'active' : ''} onClick={() => setI(k)} />)}
          </div>
        </>
      )}
    </div>
  )
}

// ---------------------------------------------------------------- a title's header

// The looping video behind a title (canvas/): a film's or an episode's own, the one of
// what a show plays next, or an album's from its songs. Drawn only where one exists.
export function trackIdsOf(root: Node): number[] {
  const out: number[] = []
  const walk = (n: Node) => {
    if (n.type === 'Track' && /^\d+$/.test(n.props?.itemId || '')) out.push(Number(n.props!.itemId))
    for (const c of n.children || []) walk(c)
  }
  walk(root)
  return out
}
// The app's own parts of a page (host.tsx, Slots), where it has them.
function Extras(p: { place: 'tools' | 'below'; header: ViewOf<'DetailHeader'>['node']; doc: Document }) {
  const C = slot('detailExtras')
  return C ? <Suspense fallback={null}><C {...p} /></Suspense> : null
}
function Native({ children, node, view, inert }: { view: string; inert: boolean; node: View; children: ReactNode }) {
  const C = slot('moduleView')
  if (C && view.includes('.')) {
    // What is for the page around the view isn't told to it.
    const { view: _, ownHeading: __, fallback: ___, ...params } = (node.node.props ?? {}) as Record<string, unknown>
    return <C view={view} params={params} inert={inert} />
  }
  // The cover flow is the renderer's own, over the covers sent inside; with none yet, the sections say why.
  const covers = view === 'coverFlow' ? coverSection(node) : undefined
  return covers ? <CoverFlow section={covers} /> : <>{children}</>
}
function HeaderCanvas({ header, doc }: { header: ViewOf<'DetailHeader'>['node']; doc: Document }) {
  const p = header.props || {}
  const AlbumCanvas = slot('albumCanvas'), TitleCanvas = slot('titleCanvas')
  if (p.kind === 'album') {
    const ids = trackIdsOf(doc.root)
    return ids.length && AlbumCanvas ? <Suspense fallback={null}><AlbumCanvas trackIds={ids} /></Suspense> : null
  }
  const own = p.itemId || ''
  const plays = p.actions?.find((b) => b.action.type === 'play')?.action.item || ''
  const id = /^\d+$/.test(own) ? Number(own) : /^\d+$/.test(plays) ? Number(plays) : 0
  return id && TitleCanvas ? <Suspense fallback={null}><TitleCanvas itemId={id} /></Suspense> : null
}

// Titles whose cover is square: what stands in for a missing one is square too.
const SQUARE_KINDS = ['album', 'podcast', 'audiobook', 'collection', 'playlist']
const COVERED_KINDS = ['collection', 'playlist']
// The titles whose page has the music look (music-pages.css): a header tinted by the cover, and the kind over the title.
const MUSIC_KINDS = ['album', 'playlist', 'artist']
const musicKind = (kind: string | undefined) => (kind === 'album' ? t('Album') : kind === 'playlist' ? t('Playlist') : kind === 'artist' ? t('Artist') : '')

function DetailHeaderView({ view }: { view: ViewOf<'DetailHeader'> }) {
  const page = usePage()
  const p = view.node.props || {}
  const { poster } = p.images || {}
  const backdrop = wide(p.images?.backdrop)
  const layout = p.layout || 'backdrop'
  const [open, setOpen] = useState(false)
  const logo = picture(p.images?.logo)
  // An artist's page leads with playing what it is about; what the server sends (a station) stands beside that.
  const sent = buttonsOf(p.actions)
  const whole = p.kind === 'artist' && p.itemId && !sent.some((b) => b.action.type === 'play' && b.action.params?.radio !== true) ? p.itemId : ''
  const buttons: ActionButton[] = !whole ? sent : [
    { id: 'play-all', label: t('Play'), icon: 'play', primary: true, action: { type: 'play', item: whole } },
    { id: 'shuffle-all', label: t('Shuffle'), icon: 'shuffle', action: { type: 'play', item: whole, params: { shuffle: true } } },
    ...sent.map((b) => ({ ...b, primary: false })),
  ]
  const primary = buttons.find((b) => b.primary)
  // The first menuAfter buttons stand on their own; the rest are in a More menu (an album's Add to queue, Go to artist, Share).
  const menuAfter = p.menuAfter && p.menuAfter > 0 && p.menuAfter < buttons.length ? p.menuAfter : 0
  const standing = menuAfter ? buttons.slice(0, menuAfter) : buttons
  const inMenu = menuAfter ? buttons.slice(menuAfter) : []
  const overview = view.text.overview
  // A film's, a show's, an episode's: Play, a few beside it, the rest and the app's own in one menu.
  const bar = titleBar(p.kind)
  // Said beside the progress line where there is one; barely started, not at all.
  const left = bar ? p.facts?.find((f) => f.id === 'remaining') : undefined
  const split = splitActions(buttons, p.kind)
  const ownActions = useTitleActions((bar || p.kind === 'track' || MUSIC_KINDS.includes(p.kind || '')) && !page.inert)
  // The ones known first (Play from the start, Play on…, Watch party, Download), whoever offers them; then the rest; what
  // looks after the title last.
  type Entry = MenuEntry & { key: string }
  const menu: MenuEntry[] = !bar ? [] : menuOf<Entry>(
    split.rest.flatMap((b): Entry[] => {
      if (appsOwn(b)) return []
      const step = plan(b.action, { externalLinks: page.layout.externalLinks })
      if (step.do === 'nothing') return []
      return step.do === 'go' && !page.inert ? [{ key: b.id, label: b.label, icon: sduiIcon(b.icon), to: step.to }] : [{ key: b.id, label: b.label, icon: sduiIcon(b.icon), onSelect: () => { if (!page.inert) page.act(b.action, view) } }]
    }),
    ownActions.map((o): Entry => ({ key: o.key, label: o.label, icon: o.icon, to: o.to, onSelect: o.onSelect, danger: o.danger })),
    split.beside.map((b) => b.id),
  ).flatMap((group, n): MenuEntry[] => (n ? [{ kind: 'separator', key: 'line' + n }, ...group] : group))
  // With no backdrop the header is short, and a title with no poster stands a placeholder of its own in the poster's
  // place. Without either column the words have the whole width, never the narrow poster column.
  // A collection's or a playlist's short header keeps the placeholder too, so the page isn't just a name.
  const stands = !poster && (layout === 'poster' || (!backdrop && layout !== 'compact') || (layout === 'compact' && COVERED_KINDS.includes(p.kind || '')))
  const music = MUSIC_KINDS.includes(p.kind || '')
  // Their look comes with them: nothing else pays for it.
  useLayoutEffect(() => { if (music) void import('../music-pages.css') }, [music])
  const cover = music ? picture(poster) : ''
  // The faint wash of the cover's colour, only where no picture is behind the words.
  const header = useRef<HTMLDivElement | null>(null)
  const wash = useWash(header, p.accent, !!p.ambient && (!backdrop || layout === 'compact'))
  // More is offered where the words are cut short as drawn, whatever their length.
  const words = useRef<HTMLParagraphElement | null>(null)
  const [cut, setCut] = useState(false)
  useLayoutEffect(() => {
    const el = words.current
    if (!el || open) return
    const read = () => setCut(el.scrollHeight > el.clientHeight + 2)
    read()
    if (typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(read)
    ro.observe(el)
    return () => ro.disconnect()
  }, [overview, open])
  const button = (b: (typeof buttons)[number]) => {
    if (appsOwn(b)) return null
    const step = plan(b.action, { externalLinks: page.layout.externalLinks })
    if (step.do === 'nothing') return null
    const icon = b.glyph ? <i className={'sdui-glyph g-' + b.glyph} aria-hidden="true">{b.glyph.toUpperCase()}</i> : sduiIcon(b.icon)
    // The main action is a filled button; the others, as on every app, an icon with its name under it.
    const cls = b.primary ? 'btn primary' : 'sdui-action'
    const body = b.primary ? <>{icon} <span>{b.label}</span></> : <><span className="sdui-action-icon">{icon}</span><span className="sdui-action-label">{b.label}</span></>
    const on = !b.primary && b.pressed ? true : undefined
    if (step.do === 'go' && !page.inert) return <Link key={b.id} className={cls} to={step.to} data-button={b.primary ? 'main' : ''} data-tv-first={b === primary || undefined}>{body}</Link>
    return <button key={b.id} type="button" className={cls} aria-pressed={on} data-button={b.primary ? 'main' : ''} data-tv-first={b === primary || undefined} onClick={() => !page.inert && page.act(b.action, view)}>{body}</button>
  }
  return (
    <div ref={header} {...drawn(view)} {...stop(view)} className={'sdui-detail layout-' + layout + (bar ? ' sdui-title' + (backdrop && layout !== 'compact' ? ' sdui-title-wide' : '') : '') + (wash ? ' washed' : '')} data-kind={p.kind || undefined} role="region" aria-label={view.label} style={scopeStyle(view.node)}>
      {/* The cover once more, large and out of focus, as the header's colour: one still layer (music-pages.css). */}
      {music && cover && !backdrop && <div className="sdui-music-tint" aria-hidden="true" style={{ '--cover': `url("${cover}")` } as CSSProperties} />}
      {wash && <div className="sdui-wash" aria-hidden="true" style={{ '--wash': wash } as CSSProperties} />}
      {layout !== 'compact' && (
        <div className={'detail-hero' + (backdrop ? '' : ' bare')}>
          <div className="bg" style={backdrop ? { backgroundImage: `url("${backdrop}")` } : undefined} />
          {!page.inert && <HeaderCanvas header={view.node} doc={page.doc} />}
          <div className="shade" />
        </div>
      )}
      <div className={'detail' + (layout === 'compact' ? ' compact' : '') + (!poster && !stands ? ' solo' : '')}>
        {poster && <div><div className={'poster' + (poster.aspect === '1/1' ? ' square' : '')}><Picture image={poster} kind={p.kind} title={p.title} /></div></div>}
        {stands && <div><div className={'poster' + (SQUARE_KINDS.includes(p.kind || '') ? ' square' : '')}><Picture image={undefined} kind={p.kind} title={p.title} /></div></div>}
        <div>
          {music && <p className="sdui-kind-label">{musicKind(p.kind)}</p>}
          {logo ? <h1 className="sdui-logo" data-part="title"><img src={logo} alt={view.text.title || ''} /></h1> : <h1 className={(view.text.title?.length ?? 0) > 56 ? 'sdui-longname' : undefined} data-part="title">{view.text.title}</h1>}
          {view.text.tagline && <div className="tagline" data-part="tagline">{view.text.tagline}</div>}
          <Facts facts={left ? p.facts?.filter((f) => f !== left) : p.facts} detail={!!slot('detailExtras')} />
          {/* How far it was watched, right above Resume; beside it the time left, which the server
              sends as a fact. A few
              seconds of it are no start: nothing is said until there is a line to see. */}
          {view.progress !== undefined && view.progress >= 1 && (
            <div className="sdui-detail-resume">
              <div className="sdui-detail-progress" data-part="progress" role="progressbar" aria-label={t('Watched')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={view.progress}><i style={{ width: view.progress + '%' }} /></div>
              {left && <span className="sdui-detail-left">{left.value}</span>}
            </div>
          )}
          {bar ? (
            /* A film, a show, an episode: Play, at most three actions beside it, and one "…" with all the rest, the
               app's own included (detailActions.ts). One container, never more than five parts: none can stand alone. */
            <div className="actions sdui-detail-actions sdui-detail-bar" data-nav-group>
              {split.main && button(split.main)}
              {/* The others are one group: where the line is too narrow (large text on a phone) the whole group goes under Play, never one of them. */}
              <div className="sdui-detail-beside" style={{ '--beside': split.beside.length } as CSSProperties}>
              {split.beside.map(button)}
              {menu.length > 0 && (
                <Menu label={t('More for {title}', { title: p.title || '' })} items={menu} align="start"
                  trigger={(props) => <button type="button" className="sdui-action sdui-action-more" aria-label={t('More for {title}', { title: p.title || '' })} title={t('More')} {...props}><span className="sdui-action-icon"><IconMore /></span></button>} />
              )}
              </div>
              {!page.inert && <Extras place="tools" header={view.node} doc={page.doc} />}
            </div>
          ) : (<>
          {/* The main action, then the rest (Watch later, Mark watched, Download, Share) as icons with their names, lined up
              under the title on a wide screen and centred under a full-width Play on a phone (sdui.css). */}
          <div className="actions sdui-detail-actions" data-nav-group>
            {standing.filter((b) => b.primary).map(button)}
            {(standing.some((b) => !b.primary) || inMenu.length > 0 || ownActions.length > 0) && (
              <div className="sdui-detail-more">
                {standing.filter((b) => !b.primary).map(button)}
                {(inMenu.length > 0 || ownActions.length > 0) && (
                  <Pop label={t('More for {title}', { title: p.title || '' })} icon={<><span className="sdui-action-icon"><IconMore /></span><span className="sdui-action-label">{t('More')}</span></>} className="sdui-action">
                    {(close) => (
                      <div className="mp-menu" role="menu">
                        {inMenu.map((b) => {
                          if (appsOwn(b)) return null
                          const step = plan(b.action, { externalLinks: page.layout.externalLinks })
                          if (step.do === 'nothing') return null
                          const icon = sduiIcon(b.icon)
                          if (step.do === 'go' && !page.inert) return <Link key={b.id} role="menuitem" className="mh-menu-link" data-button={b.primary ? 'main' : ''} to={step.to} onClick={close}>{icon} <span>{b.label}</span></Link>
                          return <button key={b.id} type="button" role="menuitem" data-button={b.primary ? 'main' : ''} onClick={() => { close(); if (!page.inert) page.act(b.action, view) }}>{icon} <span>{b.label}</span></button>
                        })}
                        {ownActions.map((o) => <button key={o.key} type="button" role="menuitem" aria-haspopup={o.dialog ? 'dialog' : undefined} onClick={() => { close(); o.onSelect?.() }}>{o.icon} <span>{o.label}</span></button>)}
                      </div>
                    )}
                  </Pop>
                )}
              </div>
            )}
            {!page.inert && <Extras place="tools" header={view.node} doc={page.doc} />}
          </div>
          </>)}
          {/* Where the app puts the page's own menu (Manage) on a phone, under the actions: over the picture's corner it lay on the artwork's lettering. */}
          {!page.inert && <div className="sdui-detail-manage" data-sdui-manage="" />}
          {overview && (
            <div className="sdui-overview">
              <p ref={words} className={'overview' + (open ? '' : ' sdui-clamp')} data-part="overview" style={open ? undefined : clamp(view.lines.overview)}>{overview}</p>
              {(cut || open) && <button type="button" className="btn sm ghost" aria-expanded={open} onClick={() => setOpen((o) => !o)}>{open ? t('Less') : t('More')}</button>}
            </div>
          )}
          {!page.inert && <Extras place="below" header={view.node} doc={page.doc} />}
        </div>
      </div>
    </div>
  )
}

// ---------------------------------------------------------------- cast and crew

// A row of portraits that scrolls sideways, with the arrows the app's other rows have.
function PortraitRow({ views, label, labelledBy, reducedMotion }: { views: CardDrawn[]; label: string; labelledBy?: string; reducedMotion: boolean }) {
  const row = useRef<HTMLDivElement | null>(null)
  const prev = useRef<HTMLButtonElement | null>(null)
  const next = useRef<HTMLButtonElement | null>(null)
  useEffect(() => {
    const el = row.current
    if (!el) return
    let frame = 0
    const update = () => {
      frame = 0
      if (prev.current) prev.current.hidden = el.scrollLeft < 8
      if (next.current) next.current.hidden = el.scrollLeft + el.clientWidth >= el.scrollWidth - 8
    }
    const later = () => { if (!frame) frame = requestAnimationFrame(update) }
    update()
    el.addEventListener('scroll', later, { passive: true })
    const size = new ResizeObserver(later)
    size.observe(el)
    return () => { el.removeEventListener('scroll', later); size.disconnect(); cancelAnimationFrame(frame) }
  }, [views.length])
  const by = (dir: number) => { const el = row.current; if (el) el.scrollBy({ left: dir * el.clientWidth * 0.8, behavior: reducedMotion ? 'auto' : 'smooth' }) }
  return (
    <div className="row-wrap">
      <button ref={prev} type="button" className="row-arrow prev" tabIndex={-1} aria-hidden="true" aria-label={t('Back in this row')} title={t('Back in this row')} onClick={() => by(-1)} hidden><IconLeft /></button>
      <div className="row sdui-portraits" ref={row} data-nav-group role="list" aria-labelledby={labelledBy} aria-label={labelledBy ? undefined : label}>
        {views.map((c) => <div role="listitem" key={c.id} className="sdui-item"><CardView view={c} /></div>)}
      </div>
      <button ref={next} type="button" className="row-arrow next" tabIndex={-1} aria-hidden="true" aria-label={t('More in this row')} title={t('More in this row')} onClick={() => by(1)} hidden><IconRight /></button>
    </div>
  )
}

// Who is in a title and who made it (docs/SDUI.md, "Cast and crew"): every part of it (the cast,
// the guest stars, then each department of the crew) as a heading and a row of the same person
// cards, the picture or initials over the name and the part played or the job, each opening that
// person's page. Parts that fit side by side share a line, a thin rule between them (creditLines,
// the same rule on every client); a part wider than the line has its own row that scrolls sideways.
// Show all asks for everyone in place of the first few.
function CreditsView({ view, depth }: { view: ViewOf<'Credits'>; depth: number }) {
  const page = usePage()
  const p = view.node.props || {}
  const id = 'sdui-h-' + view.id
  const groups = creditGroups(p)
  const busy = page.busy(view.id)
  const failed = view.state === 'error' || page.failed(view.id)
  const more = view.hasMore && !failed
  const title = view.text.title
  // With many people, a box finds someone by name, part or job across every part. Typing asks for everyone first
  // (Show all), so no one is missed for not having been sent yet.
  const total = Math.max(p.total || 0, view.children.length)
  const findable = total > CREDITS_FIND_FROM && !failed
  const [query, setQuery] = useState('')
  const finding = findable && query.trim() !== ''
  const asked = useRef(false)
  useEffect(() => {
    if (finding && more && !busy && !asked.current) { asked.current = true; page.more(view.id) }
  }, [finding, more, busy, page, view.id])
  const byGroup = new Map<string, CardDrawn[]>()
  for (const c of cardsOf(view)) {
    if (finding && !creditMatches(c.text.title || '', c.text.subtitle || '', query)) continue
    const g = c.node.props?.group || ''
    byGroup.set(g, [...(byGroup.get(g) || []), c])
  }
  const rows = groups.filter((g) => byGroup.get(g.id)?.length)
  const found = rows.reduce((n, g) => n + (byGroup.get(g.id)?.length || 0), 0)
  // The room the lines have, and the space between cards as drawn (a row's gap); a divider takes a gap each side.
  const body = useRef<HTMLDivElement | null>(null)
  const [room, setRoom] = useState({ width: 0, gap: 0 })
  useLayoutEffect(() => {
    const el = body.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const measure = () => {
      const row = el.querySelector('.row')
      const gap = row ? parseFloat(getComputedStyle(row).columnGap) || 0 : 0
      setRoom((r) => (r.width === el.clientWidth && r.gap === gap ? r : { width: el.clientWidth, gap }))
    }
    measure()
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [])
  const card = (view.cardWidth || 140) * page.pt
  const lines = creditLines(rows.map((g) => ({ id: g.id, cards: byGroup.get(g.id)?.length || 0 })), room.width, card, room.gap, room.gap * 2 + 1)
  const label = (g: string) => rows.find((r) => r.id === g)!
  const part = (gid: string, shared: boolean) => {
    const g = label(gid)
    const hid = `${id}-${g.id}`
    // The only part needs no heading of its own under "Cast and crew", unless it has its own "more".
    const hidden = finding ? 0 : g.total - g.shown
    const own = rows.length > 1 || hidden > 0
    const n = byGroup.get(g.id)?.length || 0
    return (
      <div key={g.id} className="sdui-credits-part" data-credits-part={g.id} data-shown={g.shown} data-total={g.total} style={shared ? { width: Math.min(room.width, n * card + (n - 1) * room.gap) } : undefined}>
        {own && (
          <div className="sdui-credits-subhead">
            <h3 id={hid} className="sdui-credits-sub">{g.label}</h3>
            {hidden > 0 && !busy && more && <button type="button" className="sdui-credits-more" onClick={() => page.more(view.id)} aria-label={t('Show all of {title}', { title: g.label })}>{tn('{count} more', '{count} more', hidden)}</button>}
          </div>
        )}
        <PortraitRow views={byGroup.get(g.id) || []} label={g.label} labelledBy={own ? hid : undefined} reducedMotion={page.reducedMotion} />
      </div>
    )
  }
  return (
    <section className="hub sdui-credits" {...drawn(view)} style={{ ...cardVars(view, page.pt), ...scopeStyle(view.node) }} data-sdui-section={depth === 1 ? view.id : undefined}
      data-credits-for={view.id} role="region" aria-labelledby={title ? id : undefined} aria-label={title ? undefined : view.label} aria-busy={busy || undefined}>
      <div className="hub-head" data-sdui-head>
        <div className="sdui-head-text">{title && <h2 id={id} className="sdui-clamp" data-part="title" style={clamp(view.lines.title)}>{title}</h2>}</div>
        {findable && (
          <div className="sdui-credits-find" role="search">
            <IconSearch aria-hidden="true" />
            <input className="input" type="search" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => { if (e.key === 'Escape' && query) { e.stopPropagation(); setQuery('') } }}
              aria-label={t('Find in the cast and crew')} placeholder={t('Find in the cast and crew')} autoComplete="off" spellCheck={false} disabled={page.inert} />
          </div>
        )}
        {more && !finding && <button type="button" className="btn sm" data-part="more" data-button="" onClick={() => page.more(view.id)} disabled={busy} aria-label={title ? t('Show all of {title}', { title }) : t('Show all of the cast and crew')}>{tx(p.more?.label) || t('Show all')}</button>}
      </div>
      {findable && <p className="sdui-credits-found muted" role="status">{finding && !busy ? (found ? t('Matches: {count}', { count: found }) : t('No one in the cast and crew matches “{query}”.', { query: query.trim() })) : ''}</p>}
      {failed ? <StateLine view={view} /> : (
        <div className="sdui-credits-body" ref={body}>
          {lines.map((line) => (
            <div key={line.join(' ')} className="sdui-credits-line" data-credits-line data-shared={line.length > 1 || undefined}>
              {line.map((gid, i) => <Fragment key={gid}>{i > 0 && <span className="sdui-credits-sep" aria-hidden="true" style={{ marginInline: room.gap }} />}{part(gid, line.length > 1)}</Fragment>)}
            </div>
          ))}
        </div>
      )}
    </section>
  )
}

// ---------------------------------------------------------------- seasons and tracks

// The show a page is about, from its header ("show-5"), or ''.
function showOf(root: Node): string {
  // A show's page, or a season's, says so by its kind; its id is whatever the server gave it.
  const h = firstOf(root, 'DetailHeader')?.props
  return h?.kind === 'show' || h?.kind === 'season' ? h.itemId || '' : ''
}

/** With more seasons than this their names no longer fit one line: they are drawn as their numbers, all in sight. */
const NAMED_SEASONS = 7

/** Brings `el` to the middle of the part of the page that scrolls it (a strip, a row), and leaves the page where it is. */
function within(box: HTMLElement | null | undefined, el: HTMLElement | null | undefined) {
  if (!box || !el) return
  const b = box.getBoundingClientRect(), r = el.getBoundingClientRect()
  box.scrollLeft += r.left + r.width / 2 - b.left - b.width / 2
  box.scrollTop += r.top + r.height / 2 - b.top - b.height / 2
}

function SeasonListView({ view }: { view: ViewOf<'SeasonList'> }) {
  const page = usePage()
  const p = view.node.props || {}
  const seasons = p.seasons || []
  const showId = showOf(page.doc.root)
  // Cards or a playlist: the server draws the profile's choice, else the show's, else its default.
  const list = p.style === 'list'
  // The episode the show's Play button starts is the next one to watch: its card says so.
  const next = showId ? buttonsOf(firstOf(page.doc.root, 'DetailHeader')?.props?.actions).find((b) => b.primary && b.action.type === 'play')?.action.item : undefined
  const chosen = seasons.find((s) => s.selected) ?? seasons[0]
  const url = page.doc.personal?.url
  const mayChoose = !!url && (page.doc.personal?.allow || []).includes('view')
  const pick = (v: EpisodeView) => {
    chooseEpisodeView(showId, v)
    if (mayChoose) putView(url!, view.id, v).catch((e) => toast((e as Error).message || t('Could not save that'), { tone: 'danger' }))
  }
  const waiting = loading(view, page.busy(view.id) && view.children.length === 0)
  // Every season by its number, where each has its own in its name.
  const many = seasons.length > NAMED_SEASONS && seasons.every((s) => !s.number || tx(s.title).includes(String(s.number)))
  useLayoutEffect(() => { void import('../seasons.css') }, [])
  const cards = cardsOf(view)
  const nextAt = next ? cards.findIndex((c) => c.node.props?.playId === next) : -1
  const strip = useRef<HTMLDivElement | null>(null)
  // The chosen season stands in sight, and on a television, whose episodes are one row, so does the next one to watch.
  useEffect(() => {
    const show = () => within(strip.current, strip.current?.querySelector<HTMLElement>('.active'))
    show()
    if (!strip.current || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(show)
    ro.observe(strip.current)
    return () => ro.disconnect()
  }, [chosen?.number, many])
  useEffect(() => {
    const row = box.current
    if (!row || row.contains(document.activeElement)) return
    if (nextAt < 1) { row.scrollLeft = 0; return }
    // The one before it starts the row, whole: what was seen last, then what comes next.
    const r = row.children[nextAt - 1].getBoundingClientRect(), b = row.getBoundingClientRect(), pad = parseFloat(getComputedStyle(row).paddingInlineStart) || 0
    row.scrollLeft += getComputedStyle(row).direction === 'rtl' ? r.right - b.right + pad : r.left - b.left - pad
  }, [chosen?.number, nextAt, waiting])
  // A season's number, typed on a keyboard or a remote with numbers, goes to it: 1, then 4, is season 14.
  const typed = useRef({ number: '', at: 0 })
  const onDigit = (e: React.KeyboardEvent) => {
    const keys = strip.current ? Array.from(strip.current.children) as HTMLElement[] : []
    if (!many || e.ctrlKey || e.metaKey || e.altKey || !/^([0-9]|Home|End)$/.test(e.key)) return
    e.preventDefault()
    e.stopPropagation()
    if (e.key.length > 1) { keys[e.key === 'Home' ? 0 : keys.length - 1]?.focus(); return }
    const of = (n: string) => keys[seasons.findIndex((s) => String(s.number) === n)]
    const longer = e.timeStamp - typed.current.at < 1500 ? typed.current.number + e.key : e.key
    const number = of(longer) ? longer : e.key
    typed.current = { number, at: e.timeStamp }
    of(number)?.focus()
  }
  const toNext = () => {
    const card = box.current?.children[nextAt]
    card?.querySelector<HTMLElement>('.t')?.focus({ preventScroll: true })
    card?.scrollIntoView({ block: 'center', behavior: page.reducedMotion ? 'auto' : 'smooth' })
  }
  // As cards, the episodes are a grid whose column count is set by the width (sdui.css); a remote's
  // arrows move by row and column in it, so the page is told how many columns are drawn. A playlist is one.
  const box = useRef<HTMLDivElement | null>(null)
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const work = () => page.columns(view.id, list ? 1 : Math.max(1, getComputedStyle(el).gridTemplateColumns.split(' ').filter(Boolean).length))
    work()
    if (list || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(work)
    ro.observe(el)
    return () => ro.disconnect()
  }, [list, view.id]) // eslint-disable-line react-hooks/exhaustive-deps
  // On a season's own page its name is the page's heading already, until another season is chosen there.
  const about = firstOf(page.doc.root, 'DetailHeader')?.props
  const own = about?.kind === 'season' && !!chosen && about.title === chosen.title
  const heading = (
    <div className="sdui-season-head">
      {chosen && <h2 className="sdui-season-one"><span data-button={seasons.length === 1 && chosen.selected ? 'main' : ''}>{own ? t('Episodes') : tx(chosen.title)}</span>{!!chosen.count && <bdi className="muted">{seasonCount(chosen)}</bdi>}</h2>}
      {/* Far down the season: a way straight to it. */}
      {nextAt > 3 && !page.tv && !page.inert && <button type="button" className="ep-jump" onClick={toNext}><span>{t('Up next')}: <bdi>{cards[nextAt].text.title}</bdi></span><IconDown /></button>}
      {showId && !page.inert && (seasons.length > 1 || view.children.length !== 1) && (
        <div className="sdui-episode-view">
          <Suspense fallback={null}>
            <ViewGear heading={t('Show episodes as')} value={list ? 'list' : 'cards'} onChange={(v) => pick(v as EpisodeView)} options={[{ value: 'cards', label: t('Cards') }, { value: 'list', label: t('Playlist') }]} />
          </Suspense>
        </div>
      )}
    </div>
  )
  return (
    <section className={'sdui-seasons' + (many ? ' many' : '')} {...drawn(view)} role="region" aria-label={view.label} style={{ ...cardVars(view, page.pt), ...scopeStyle(view.node) }} data-sdui-section={view.id}>
      {/* The seasons to choose from (more than one), then the chosen one's name with how many episodes it has, and the
          gear for Cards or Playlist at the far end. Seasons drawn as numbers come after that name, which says what they are. */}
      {(seasons.length > 0 || (showId && !page.inert)) && (
        <div className="sdui-season-bar" data-sdui-head data-nav-group>
          {many && heading}
          {seasons.length > 1 && (
            <div ref={strip} className="sdui-season-tabs" role="group" aria-label={t('Seasons')} onKeyDown={onDigit}>
              {seasons.map((s) => {
                const on = s.selected === true
                const seen = s.count ? Math.round((1 - (s.unwatched ?? 0) / s.count) * 100) : 0
                return (
                  // As numbers they are one stop for Tab, and the arrows go among them.
                  <button key={s.number} type="button" className={'sdui-season' + (on ? ' active' : '')} aria-pressed={on} aria-label={seasonName(tx(s.title), seasonCount(s), on)}
                    tabIndex={many && s !== chosen ? -1 : undefined} title={many ? tx(s.title) : undefined}
                    onClick={() => { if (!on && s.url) page.more(view.id, s.url, true) }}>
                    <span className="t" data-button={on ? 'main' : ''}>{many && s.number ? s.number : tx(s.title)}</span>
                    {many && seen > 0 && <i className="seen" style={{ inlineSize: seen + '%' }} />}
                  </button>
                )
              })}
            </div>
          )}
          {!many && heading}
        </div>
      )}
      <StateLine view={view} />
      <div ref={box} className={list ? 'sdui-episode-list' : 'sdui-episode-grid'} role="list" aria-label={t('Episodes')} data-nav-group aria-busy={page.busy(view.id) || undefined}>
        {waiting ? Array.from({ length: list ? 4 : 6 }, (_, k) => <div key={k} className={'episode sdui-ph' + (list ? '' : ' ep-card')} aria-hidden="true"><span className="thumb"><i className="skel" /></span><div className="info" /></div>)
          : cards.map((c) => <div role="listitem" key={c.id}><EpisodeRow view={c} next={!!next && c.node.props?.playId === next} compact={list} synopsis={p.showSynopsis !== false} picture={p.playlistPictures !== false} /></div>)}
      </div>
      {view.hasMore && !waiting && <Near more onNear={() => page.more(view.id)} />}
    </section>
  )
}

// A season's count beside its name: "10 episodes", or "3 of 10 left" part way through; '' when unknown.
function seasonCount(s: SeasonTab): string {
  const { count = 0, unwatched: left = 0 } = s
  if (!(count > 0)) return ''
  if (left > 0 && left < count) return tn('{left} of {count} left', '{left} of {count} left', count, { left })
  return tn('{count} episode', '{count} episodes', count)
}

// A season tab's name for screen readers: "Season 2, 3 of 10 left, selected".
function seasonName(title: string, count: string, on: boolean): string {
  const named = count ? t('{season}, {count}', { season: title, count }) : title
  return on ? t('{tab}, selected', { tab: named }) : named
}

// One episode. As a card: its still (which plays it) with the running time and how far it was watched on it, then its name
// as the page has it ("5. …") and a short synopsis. In a playlist: a row, with a small still at the left (how far through and
// the watched tick on it) unless the page turns playlistPictures off.
function EpisodeRow({ view, next, compact, synopsis, picture }: { view: CardDrawn; next: boolean; compact: boolean; synopsis: boolean; picture: boolean }) {
  const page = usePage()
  const p = view.node.props || {}
  const { text, lines } = view
  const watched = view.shows?.includes('watched')
  const still = (
    <>
      <Picture image={p.image} kind={p.kind} icon={p.icon} />
      {view.progress !== undefined && <span className="progress" data-part="progress"><i style={{ width: Math.min(100, view.progress) + '%' }} /></span>}
      {watched && <span className="badge seen" data-part="watched"><IconCheck /></span>}
    </>
  )
  // The still is for a pointer: the row's own button does the same for everyone else, and where it can be played, plays it.
  const press = () => { if (!page.inert) page.act(p.playId ? { type: 'play', item: p.playId } : view.node.action, view) }
  const words = synopsis && text.synopsis && <p className="sdui-clamp" data-part="synopsis" style={clamp(lines.synopsis)}>{text.synopsis}</p>
  const name = <Pressable part view={view} className="t" title={text.title}><span className="sdui-clamp" data-part="title" style={clamp(lines.title)}><bdi>{text.title}</bdi></span></Pressable>
  const upNext = next && !watched && <span className="ep-next">{t('Up next')}</span>
  if (compact) {
    return (
      <div {...drawn(view)} data-style={p.style} className={'episode compact' + (picture ? ' has-still' : '') + (watched ? ' seen' : '') + (upNext ? ' next' : '')} data-around={view.id}>
        {picture && <button type="button" className="thumb" tabIndex={-1} aria-hidden="true" onClick={press}>{still}</button>}
        <div className="info">
          {upNext}
          {name}
          {text.subtitle && <div className="sub sdui-clamp" data-part="subtitle" style={clamp(lines.subtitle)}><bdi>{text.subtitle}</bdi></div>}
          {words}
        </div>
      </div>
    )
  }
  return (
    <div {...drawn(view)} data-style={p.style} className={'episode ep-card' + (watched ? ' seen' : '') + (upNext ? ' next' : '')} data-around={view.id}>
      <button type="button" className="thumb" tabIndex={-1} aria-hidden="true" onClick={press}>
        {still}
        {p.playId && <span className="play"><span><IconPlay /></span></span>}
        {text.subtitle && <span className="ep-time sdui-clamp" data-part="subtitle" style={clamp(lines.subtitle)}><bdi>{text.subtitle}</bdi></span>}
      </button>
      <div className="info">
        {upNext}
        {name}
        {words}
      </div>
    </div>
  )
}

function Heart({ on, title, toggle }: { on: boolean; title: string; toggle: () => void }) {
  return <button type="button" className={'btn icon sm tl-heart' + (on ? ' on' : '')} aria-pressed={on} aria-label={t('Like {title}', { title })} onClick={toggle}>{sduiIcon('heart')}</button>
}
function MoreButton({ title, press }: { title: string; press: (at: Element) => void }) {
  return <button type="button" className="btn icon sm tl-more" aria-haspopup="menu" aria-label={t('More for {title}', { title })} onClick={(e) => press(e.currentTarget)}><IconMore /></button>
}
// An app without song tools: no hearts, and the menu has only what a page can do by itself.
const useNoSongs = (): SongTools | null => null

function TrackListView({ view }: { view: ViewOf<'TrackList'> }) {
  const page = usePage()
  const { libraries, audio: { current, playing } } = useHost()
  // Hearts and stations are for music: an album's or artist's page, or a music library's own lists.
  const head = firstOf(page.doc.root, 'DetailHeader')?.props
  const library = String(page.doc.page.params?.library ?? '')
  const music = head ? ['album', 'artist', 'playlist'].includes(head.kind || '') : libraries.find((l) => l.id === library)?.type === 'music'
  const useSongs = slot('useSongs') ?? useNoSongs
  const tools = useSongs({ music, library })
  const [menu, setMenu] = useState<{ song: ViewOf<'Track'>; x: number; y: number } | null>(null)
  const openMenu = (song: ViewOf<'Track'>, from: Element) => { const r = from.getBoundingClientRect(); setMenu({ song, x: r.left, y: r.bottom }) }
  const waiting = loading(view, page.busy(view.id))
  const { showNumbers = true, discs: discCount = 0 } = view.node.props || {}
  const songs = view.children.filter((c): c is ViewOf<'Track'> => c.type === 'Track')
  // A release on more than one disc: a heading before each disc's songs, numbered from 1 again (the server's numbers).
  const discs = discCount > 1 && head?.kind !== 'artist'
  const discLabel = (n: number) => t('Disc {n}', { n })
  // Tracks with tick boxes (copying a disc's tracks, say): each box is a stop of its own before its row, and a box above them
  // all is ticked when every one is, mixed when some are. The server says what pressing each does.
  const ticks = songs.filter((s) => typeof s.node.props?.checked === 'boolean')
  const tickAll = view.node.props?.tickAll
  const ticked = ticks.filter((s) => s.node.props?.checked === true).length
  const tick = (a: Action | undefined, at?: View) => { if (a && !page.inert) page.act(a, at) }
  const tickName = (n: unknown, title: string) => t('Select track {n}, {title}', { n: String(n), title })
  const ids = songs.map((s) => s.node.props?.itemId || '').filter(Boolean)
  const allLiked = !!tools?.liked && ids.length > 0 && ids.every((id) => tools.liked!.has(id))
  // A list on a disc being copied is for ticking, not for playing.
  const plays = !page.inert && !ticks.length && !waiting && ids.length > 0
  // An album's header has Play and Shuffle of its own; a list elsewhere gets them here.
  const own = plays && !head && ids.length > 1
  const album = plays && head?.kind === 'album'
  const first = songs.find((s) => s.node.action)
  const chosen = menu?.song.node.props
  const entries: Entry[] = []
  if (menu && chosen?.itemId) {
    const id = chosen.itemId
    if (menu.song.node.action) entries.push({ key: 'play', label: t('Play'), action: menu.song.node.action })
    entries.push({ key: 'next', label: t('Play next'), action: { type: 'command', op: 'queue.next', item: id } })
    entries.push({ key: 'add', label: t('Add to queue'), action: { type: 'command', op: 'queue.add', item: id } })
    if (tools?.liked) entries.push({ key: 'like', label: tools.liked.has(id) ? t('Unlike') : t('Like'), action: { type: 'native', to: 'song.like' } })
    if (tools && music) entries.push({ key: 'station', label: t('Start a station'), action: { type: 'native', to: 'song.station' } })
    if (tools?.addTo && music) entries.push({ key: 'list', label: t('Add to a playlist…'), action: { type: 'native', to: 'song.addTo' } })
    if (tools?.prepare && music) entries.push({ key: 'karaoke', label: t('Get ready for karaoke'), action: { type: 'native', to: 'song.karaoke' } })
    if (tools?.lyrics && music) entries.push({ key: 'lyrics', label: t('Lyrics'), action: { type: 'native', to: 'song.lyrics' } })
    if (tools?.edit && music) entries.push({ key: 'edit', label: t('Edit details and picture'), action: { type: 'native', to: 'song.edit' } })
    if (tools?.playOn) entries.push({ key: 'on', label: t('Play on…'), action: { type: 'native', to: 'song.playOn' } })
  }
  const chose = (a: Action | undefined) => {
    const id = chosen?.itemId
    if (!a || !menu || !id) return
    if (a.to === 'song.like') tools?.like([id], !tools.liked?.has(id))
    else if (a.to === 'song.station') tools?.station(id)
    else if (a.to === 'song.addTo') tools?.addTo?.(id)
    else if (a.to === 'song.karaoke') tools?.prepare?.(id)
    else if (a.to === 'song.lyrics') tools?.lyrics?.(id, menu.song.text.title || '')
    else if (a.to === 'song.edit') tools?.edit?.(id)
    else if (a.to === 'song.playOn') tools?.playOn?.(id, menu.song.text.title || '')
    else void page.act(a, menu.song)
  }
  // Like all stands in the header beside Play and Shuffle, where the page has one.
  const [beside, setBeside] = useState<Element | null>(null)
  useLayoutEffect(() => { setBeside(document.querySelector('.sdui-detail-more, .sdui-detail-beside')) })
  const likeWord = allLiked ? t('Unlike all') : t('Like all')
  const heartIcon = <svg viewBox="0 0 24 24" width="1.2em" height="1.2em" aria-hidden="true" fill={allLiked ? 'currentColor' : 'none'} stroke="currentColor" strokeWidth="2"><path d="M12 20.5C4.5 15.5 3 12 3 8.8A4.8 4.8 0 0112 6.5a4.8 4.8 0 019 2.3c0 3.2-1.5 6.7-9 11.7z" /></svg>
  const heart = album && tools?.liked ? (beside
    ? <button type="button" className="sdui-action" aria-pressed={allLiked} onClick={() => tools.like(ids, !allLiked)}><span className="sdui-action-icon">{heartIcon}</span><span className="sdui-action-label">{likeWord}</span></button>
    : <IconButton size="sm" className="tl-tool" label={likeWord} aria-pressed={allLiked} onClick={() => tools.like(ids, !allLiked)}>{heartIcon}</IconButton>) : null
  return (
    <section className="sdui-tracks" {...drawn(view)} style={scopeStyle(view.node)} data-sdui-section={view.id}>
      <StateLine view={view} />
      {beside && heart && createPortal(heart, beside)}
      {(own || (!beside && heart)) && <div className="actions tl-tools">
        {own && first && <button type="button" className="btn sm primary" onClick={() => void page.act(first.node.action, first)}>{t('Play')}</button>}
        {own && tools && <button type="button" className="btn sm" onClick={() => tools.shuffle(ids)}>{t('Shuffle')}</button>}
        {!beside && heart}
      </div>}
      {head?.kind === 'artist' && songs.length > 0 && <div className="hub-head" data-sdui-head><h2>{t('Songs')}</h2></div>}
      {tickAll && ticks.length > 0 && !waiting && <label className="tl-all">
        <input type="checkbox" className="sdui-tick" checked={ticked === ticks.length} ref={(el) => { if (el) el.indeterminate = ticked > 0 && ticked < ticks.length }}
          aria-checked={ticked > 0 && ticked < ticks.length ? 'mixed' : ticked === ticks.length} disabled={page.inert} onChange={() => tick(tickAll)} />
        <span>{tx(view.node.props?.tickAllLabel) || t('Select every track')}</span>
      </label>}
      <ol className="track-list" aria-label={view.label} data-nav-group>
        {waiting ? Array.from({ length: 6 }, (_, k) => <li key={k} className="sdui-ph" aria-hidden="true"><i className="skel" /></li>) : songs.map((t, i) => {
          const p = t.node.props || {}
          const on = current != null && String(current.id) === p.itemId
          const disc = discs ? p.disc || 1 : 0
          const newDisc = discs && (i === 0 || (songs[i - 1].node.props?.disc || 1) !== disc)
          const liked = !!p.itemId && !!tools?.liked?.has(p.itemId)
          const menued = plays && !!p.itemId
          return (
            <li key={t.id} className={(on || p.playing ? 'on' : '') + (newDisc ? ' new-disc' : '') + (typeof p.checked === 'boolean' ? ' ticks' : '') + (menued ? ' has-tools' : '')} data-disc={newDisc ? discLabel(disc) : undefined}
              onContextMenu={menued ? (e) => { e.preventDefault(); setMenu({ song: t, x: e.clientX, y: e.clientY }) } : undefined}>
              {typeof p.checked === 'boolean' && <input type="checkbox" className="sdui-tick tl-tick" checked={p.checked} disabled={page.inert} onChange={() => tick(p.toggle, t)}
                aria-label={tx(p.tickLabel) || tickName(p.number ?? i + 1, t.text.title || '')} />}
              <button type="button" {...drawn(t)} aria-label={t.label} aria-current={on || p.playing ? 'true' : undefined} {...focusOf(t.node)} data-tv-first={t.node.focus?.default || undefined} onClick={() => !page.inert && page.act(t.node.action, t)}
                onKeyDown={p.rename ? (e) => { if (e.key === 'F2') { e.preventDefault(); tick(p.rename, t) } } : undefined}>
                <span className="tl-n">{(on && playing) || p.playing ? <i className="ab-eq" aria-hidden="true"><b /><b /><b /></i> : showNumbers && p.number ? p.number : ''}</span>
                <span className="tl-t"><b className="sdui-clamp" data-part="title" style={clamp(t.lines.title)}>{t.text.title}</b>{t.text.subtitle && <span className="muted" data-part="subtitle">{t.text.subtitle}</span>}
                  {t.progress !== undefined && <span className="tl-prog" data-part="progress"><i style={{ width: Math.min(100, t.progress) + '%' }} /></span>}</span>
                {t.text.duration && <span className="tl-d muted" data-part="duration">{t.text.duration}</span>}
                {p.note && <span className="tl-note muted" data-part="note">{tx(p.note)}</span>}
              </button>
              {menued && tools?.liked && <Heart on={liked} title={t.text.title || ''} toggle={() => tools.like([p.itemId!], !liked)} />}
              {menued && <MoreButton title={t.text.title || ''} press={(at) => openMenu(t, at)} />}
            </li>
          )
        })}
      </ol>
      {view.hasMore && !waiting && <Near more onNear={() => page.more(view.id)} />}
      {menu && <ActionMenu label={menu.song.text.title || t('Options')} entries={entries} x={menu.x} y={menu.y} act={chose} onClose={() => setMenu(null)} />}
      {tools?.dialog}
    </section>
  )
}

// ---------------------------------------------------------------- tabs, filters, search

function TabsView({ view, depth }: { view: ViewOf<'Tabs' | 'CrossBar'>; depth: number }) {
  const page = usePage()
  const tabs = view.children.filter((c): c is ViewOf<'Tab'> => c.type === 'Tab')
  const selected = tabs.find((t) => t.node.props?.selected === true) || tabs[0]
  // A Crossbar shows the row under focus or the pointer large beside the list: what it says and its picture, copied from the
  // row (an echo for the eye; the row itself is what a screen reader reaches).
  const cross = view.type === 'CrossBar'
  const [peek, setPeek] = useState<{ title: string; sub: string; art: string } | null>(null)
  const show = (row: Element) => {
    const text = row.querySelector('.sdui-row-text'), art = row.querySelector<HTMLImageElement>('.sdui-row-art img')
    setPeek({ title: text?.children[0]?.textContent || '', sub: text?.children[1]?.textContent || '', art: art?.currentSrc || art?.src || '' })
  }
  const aim = (e: React.SyntheticEvent) => { const row = (e.target as HTMLElement).closest?.('.sdui-row'); if (row) show(row) }
  useEffect(() => { setPeek(null) }, [selected?.id])
  // Until a row is pointed at or focused, the preview shows the first one: the column is never empty beside a full list.
  useEffect(() => {
    if (!cross || peek) return
    const row = document.getElementById('sdui-panel-' + view.id)?.querySelector('.sdui-row')
    if (row) show(row)
  })
  if (!selected) return null
  const choose = (id: string) => { const t = tabs.find((x) => x.id === id); if (t && !page.inert) page.act(t.node.action, t) }
  const panel = 'sdui-panel-' + view.id
  const icon = (t: ViewOf<'Tab'>) => sduiIcon(t.node.props?.icon)
  // A shell's own tabs beside the page's (WittyPlay's Consoles), after the tab each names, unless the page has that tab itself.
  const extra = useContext(TabsContext)
  const mine = !!extra && extra.page === page.doc.page.id && depth === 1
  const withExtra = <T extends { value: string; label: ReactNode; to?: string }>(items: T[]): T[] => {
    if (!mine || !extra) return items
    const out = [...items]
    for (const x of extra.tabs) {
      if (out.some((i) => i.value === x.id)) continue
      const at = out.findIndex((i) => i.value === x.after)
      out.splice(at < 0 ? out.length : at + 1, 0, { value: x.id, label: x.label, to: x.to } as T)
    }
    return arrangeTabs(out, extra.order, extra.hidden, selected.id)
  }
  return (
    <section className={'sdui-tabs' + (view.type === 'CrossBar' ? ' sdui-crossbar' : '')} {...drawn(view)} data-sdui-section={depth === 1 ? view.id : undefined} style={scopeStyle(view.node)}>
      <div data-sdui-tabs={view.id} data-sdui-head>
        <TabStrip label={view.label} value={selected.id} onChange={choose} panelId={panel} look={view.node.props?.style === 'segments' ? 'seg' : 'tabs'}
          items={withExtra(tabs.map((t) => ({ value: t.id, label: <>{icon(t)}<span className="sdui-clamp" data-part="title" style={clamp(t.lines.title)}>{t.text.title}</span></>,
            data: { ...drawn(t), ...focusOf(t.node) } })))} />
        {mine && extra?.end}
      </div>
      {view.type === 'Tabs' && depth === 1 && <SearchSpot at={AfterSearch} className="search-after" />}
      <div id={panel} role="tabpanel" aria-label={selected.text.title} className="sdui-stack" aria-busy={page.busy('page') || undefined}
        onFocus={cross ? aim : undefined} onMouseOver={cross ? aim : undefined}>
        {selected.children.map((c) => <Draw key={c.id} view={c} depth={depth + 1} />)}
        {cross && peek && <aside className="crossbar-preview" aria-hidden="true">{peek.art && <img src={peek.art} alt="" />}<b>{peek.title}</b>{peek.sub && <span>{peek.sub}</span>}</aside>}
      </div>
    </section>
  )
}

function FilterBarView({ view }: { view: ViewOf<'FilterBar'> }) {
  const page = usePage()
  const { sort, fields = [] } = view.node.props || {}
  const said = (o: { value: string; label: string }[]) => o.map((x) => ({ value: x.value, label: tx(x.label) }))
  const first = sort?.options[0]?.value || ''
  return (
    <div className="sdui-filters toolbar" {...drawn(view)} {...stop(view)} role="toolbar" aria-label={view.label} data-nav-group>
      {/* The filters are one line that scrolls sideways; how many titles they leave stays in sight at the end. */}
      <div className="sdui-filters-line">
      {!!sort?.options.length && (
        <label className="sdui-filter"><span>{t('Sort')}</span>
          <Select inputSize="sm" data-button="" aria-label={t('Sort: {choice}', { choice: choiceOf(sort) })} value={sort.value} disabled={page.inert}
            onChange={(e) => page.setQuery({ sort: e.target.value === first ? '' : e.target.value, desc: '' })} options={said(sort.options)} />
          {/* The order turned around. Each starts its own way (the latest release first), which is what no desc asks for. */}
          {sort.value !== 'shuffle' && (
            <button type="button" className="btn icon sm sdui-sort-way" disabled={page.inert} aria-label={sort.desc ? t('Descending. Change to ascending') : t('Ascending. Change to descending')} title={sort.desc ? t('Descending') : t('Ascending')}
              onClick={(e) => { e.preventDefault(); page.setQuery({ desc: sort.desc ? '0' : '1' }) }}><span className={sort.desc ? undefined : 'up'}><IconDown /></span></button>
          )}
        </label>
      )}
      {fields.map((f) => (
        <label className="sdui-filter" key={f.id} data-extra={ROW_FILTERS.includes(f.id) ? undefined : ''}><span>{tx(f.label)}</span>
          <Select inputSize="sm" data-button="" aria-label={t('{filter}: {choice}', { filter: tx(f.label), choice: choiceOf(f) || t('Any') })} value={f.value || ''} disabled={page.inert}
            onChange={(e) => page.setQuery({ [f.id]: e.target.value })} options={[{ value: '', label: t('Any') }, ...said(f.options)]} />
        </label>
      ))}
      {fields.some((f) => f.value) && <button type="button" className="btn sm ghost" onClick={() => page.setQuery(Object.fromEntries(fields.map((f) => [f.id, ''])))}>{t('Clear')}</button>}
      </div>
      {view.text.count && <span className="count" role="status" data-part="count">{view.text.count}</span>}
    </div>
  )
}

const KEYS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890'.split('')

// A place the app fills on the search page (app/screens/SearchExtras).
function SearchSpot({ at, className }: { at: typeof AfterSearch; className: string }) {
  const page = usePage()
  const take = useContext(at)
  return page.doc.page.kind === 'search' && take ? <div className={className} ref={take} /> : null
}

function SearchBoxView({ view }: { view: ViewOf<'SearchBox'> }) {
  const page = usePage()
  const p = view.node.props || {}
  const onSearch = page.doc.page.kind === 'search'
  // It searches here, as the person types: the search page's own search, or the grid it names on any other page.
  const here = onSearch || !!p.target
  const param = p.target ? p.param || 'search' : 'q'
  const least = p.target ? p.minLength ?? 2 : 0
  const ask = (q: string) => { typed.current = q; page.setQuery({ [param]: q.length < least ? '' : q }) }
  const sent = p.query || ''
  // Where the box searches from a page that isn't the search page itself.
  const go = (q: string) => page.act({ type: 'navigate', to: (view.node.action?.to || '/search') + '?q=' + encodeURIComponent(q) })
  const [text, setText] = useState(sent)
  const field = useRef<HTMLInputElement | null>(null)
  const typed = useRef(sent)
  // What the server says is searched for, unless the person has typed something else since (or too little to search for).
  useEffect(() => { if (sent !== typed.current && !(typed.current.length < least && !sent)) { typed.current = sent; setText(sent) } }, [sent]) // eslint-disable-line react-hooks/exhaustive-deps
  // Where it searches in place, typing searches a moment after it stops; anywhere else Enter opens Search.
  useEffect(() => {
    if (!here || page.inert) return
    const q = text.trim()
    if (q === typed.current) return
    const t = setTimeout(() => ask(q), p.debounceMs ?? 300)
    return () => clearTimeout(t)
  }, [text, here]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (p.autofocus === true && !page.tv && !page.touch && !page.inert) field.current?.focus({ preventScroll: true }) }, []) // eslint-disable-line react-hooks/exhaustive-deps
  // Enter does what the box is for (its action), on the search page too.
  const submit = () => {
    const q = text.trim()
    if (p.target) { ask(q); return }
    if (onSearch) typed.current = q
    if (q || onSearch) go(q)
  }
  const type = (k: string) => setText((t) => t + (t && k !== ' ' ? k.toLowerCase() : k))
  // Voice, where the browser has speech recognition of its own: what is heard fills the box
  // as it comes, and searches when it ends.
  const [voice] = useState(() => !page.inert && voiceSearchAvailable())
  const [listening, setListening] = useState(false)
  const stopVoice = useRef<(() => void) | null>(null)
  useEffect(() => () => stopVoice.current?.(), [])
  const toggleVoice = () => {
    if (listening) { stopVoice.current?.(); return }
    setListening(true)
    stopVoice.current = listen((heard, final) => {
      setText(heard)
      if (final && heard) {
        if (here) ask(heard); else go(heard)
      }
    }, () => { setListening(false); stopVoice.current = null })
  }
  const clear = () => { setText(''); if (here && !page.inert) ask(''); field.current?.focus({ preventScroll: true }) }
  // Down from the box: the first result, past the filters and the scope's tabs.
  const toResults = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape' && text) { e.preventDefault(); e.stopPropagation(); clear(); return }
    if (e.key !== 'ArrowDown' || page.tv || !here) return
    const box = e.currentTarget
    const main = box.closest('main') || document
    const first = Array.from(main.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), [tabindex="0"]')).find((el) =>
      (box.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING) && !el.closest('form, [role="tablist"], .sdui-filters') && el.getAttribute('role') !== 'tab')
    if (first) { e.preventDefault(); first.focus() }
  }
  const input = (
    <form className={page.tv ? 'tvm-search-field' : 'search-page-box sdui-search'} role="search" onSubmit={(e) => { e.preventDefault(); submit() }}>
      <IconSearch />
      <input ref={field} {...drawn(view)} className="input" type="search" aria-label={view.label} placeholder={page.layout.formFactor === 'phone' && onSearch ? t('Search your libraries…') : view.text.placeholder} value={text} disabled={page.inert} autoComplete="off" spellCheck={false} aria-controls={p.target ? 'sdui-in-' + p.target : undefined}
        {...(page.tv ? {} : focusOf(view.node))} onChange={(e) => setText(e.target.value)} onKeyDown={toResults} />
      {text && <button type="button" className="btn icon sdui-clear" data-button="" onClick={clear} disabled={page.inert}><IconClose /><span className="sr-only">{tx(p.clearLabel) || t('Clear the search')}</span></button>}
      {voice && (
        <button type="button" className={'btn icon sdui-voice' + (listening ? ' on' : '')} onClick={toggleVoice} aria-pressed={listening}
          aria-label={listening ? t('Stop listening') : t('Search by voice')} title={listening ? t('Listening… press again to stop') : t('Search by voice (your browser turns speech into text)')}>
          <IconMic />
        </button>
      )}
    </form>
  )
  if (!page.tv || !onSearch) return <div data-sdui-section={view.id}>{input}</div>
  // A television: letters a remote can reach, under the field a real keyboard types in.
  return (<>
    <div className="sdui-tv-search" data-sdui-section={view.id} data-sdui-stop={view.id} {...focusOf(view.node)}>
      {input}
      <div className="tvm-keys sdui-keys" role="group" aria-label={t('Keyboard')} data-nav-group data-sdui-keys>
        {KEYS.map((k, i) => <button key={k} data-tv-first={(i === 0 && view.node.focus?.default) || undefined} type="button" className="tvm-key" onClick={() => type(k)}>{k}</button>)}
        <button type="button" className="tvm-key wide" onClick={() => type(' ')}>{t('Space')}</button>
        <button type="button" className="tvm-key wide" onClick={() => setText((x) => x.slice(0, -1))}>{t('Delete')}</button>
        <button type="button" className="tvm-key wide" onClick={() => setText('')}>{t('Clear')}</button>
      </div>
    </div>
  </>)
}

// ---------------------------------------------------------------- blocks of text and pictures

function BannerView({ view }: { view: ViewOf<'Banner'> }) {
  const page = usePage()
  const p = view.node.props || {}
  const src = picture(p.image)
  const compact = p.style === 'compact'
  const section = useRef<HTMLElement | null>(null)
  const wash = useWash(section, p.accent, !!p.ambient && !src, '.sdui-banner')
  // Filled from a source that gave neither words nor a title: there is nothing to draw.
  if (!view.text.title && !view.text.text && !p.itemId && !src) return null
  // What this app can't do (an installed app) has no button's words either.
  const words = view.node.action?.type === 'launch' ? undefined : view.text.button
  const body = (
    <>
      {src ? <span className="shuffle-art" style={{ backgroundImage: `url("${src}")` }} /> : null}
      {compact && (src ? <img className="sdui-banner-thumb" src={src} alt="" loading="lazy" /> : <span className="lib-tile-ic" aria-hidden="true">{sduiIcon(p.icon) || kindIcon(undefined)}</span>)}
      {!compact && !src && p.icon ? <span className="home-card-ic" aria-hidden="true">{sduiIcon(p.icon)}</span> : null}
      <span className="shuffle-info">
        {view.text.title && <b className="sdui-banner-title sdui-clamp" data-part="title" style={clamp(view.lines.title)}>{view.text.title}</b>}
        {view.text.text && <span className="muted sdui-clamp" data-part="text" style={clamp(view.lines.text)}>{view.text.text}</span>}
        {words && <span className="actions"><span className="btn primary" aria-hidden="true">{view.node.action?.type === 'play' ? <IconPlay /> : null} <span data-part="button">{words}</span></span></span>}
      </span>
    </>
  )
  return (
    <section ref={section} className="hub sdui-banner-section" data-sdui-section={view.id} style={scopeStyle(view.node)}>
      <Pressable view={view} className={'shuffle sdui-banner' + (compact ? ' compact' : ' promo') + (src ? ' pictured' : '') + (wash ? ' washed' : '')} style={{ ...(!compact ? { maxHeight: px(360, page.pt) } : {}), ...(wash ? { '--wash': wash } : {}) } as CSSProperties}>{body}</Pressable>
    </section>
  )
}

const TEXT_TAG: Partial<Record<string, 'h1' | 'h2' | 'h3'>> = { pageTitle: 'h1', heading: 'h2', title: 'h3' }

function TextView({ view }: { view: ViewOf<'Text'> }) {
  const page = usePage()
  const { role = 'body', align = 'start', format } = view.node.props || {}
  const text = view.text.text || ''
  const cls = `sdui-text role-${role} align-${align}` + clampClass(view.lines.text)
  const common = { ...drawn(view), className: cls, style: { ...clamp(view.lines.text), ...scopeStyle(view.node) }, 'data-sdui-section': view.id }
  if (format === 'markdown') return <div {...common} className={cls + ' sdui-md'} data-text={text}><Markdown text={text} externalLinks={page.layout.externalLinks !== false} inert={page.inert} /></div>
  const Tag = TEXT_TAG[role] || 'p'
  // Home is called Home; the greeting drawn as its title is not a second main heading.
  return <Tag {...common} aria-level={Tag === 'h1' && page.doc.page.kind === 'home' ? 2 : undefined} data-part="text">{text}</Tag>
}

const TONE: Record<string, string> = { info: 'info', success: 'ok', warning: 'warn', danger: 'danger' }

function NoticeView({ view }: { view: ViewOf<'Notice'> }) {
  const page = usePage()
  const p = view.node.props || {}
  const step = plan(view.node.action, { externalLinks: page.layout.externalLinks })
  const focus = { ...focusOf(view.node), 'data-tv-first': view.node.focus?.default || undefined, 'data-native': view.node.action?.type === 'native' ? view.node.action.to : undefined }
  const main = view.text.button && step.do !== 'nothing' ? (
    step.do === 'go' && !page.inert ? <Link className="btn sm" to={step.to} {...focus} data-part="button">{view.text.button}</Link>
      : step.do === 'open' ? <a className="btn sm" href={safeHref(step.url) || undefined} target="_blank" rel="noopener noreferrer" {...focus} data-part="button">{view.text.button}</a>
        : <button type="button" className="btn sm" {...focus} data-part="button" onClick={() => !page.inert && page.act(view.node.action, view)}>{view.text.button}</button>
  ) : null
  const { dismiss } = p
  const dismissing: Action | undefined = dismiss && { type: 'command', op: dismiss.op, params: dismiss.params || {} }
  return (
    <div {...drawn(view)} className={'ui-notice sdui-notice ' + (TONE[p.tone || ''] || 'info')} role={p.tone === 'warning' || p.tone === 'danger' ? 'alert' : 'status'} data-sdui-section={view.id} style={scopeStyle(view.node)}>
      {p.icon ? <span className="sdui-notice-ic" aria-hidden="true">{sduiIcon(p.icon)}</span> : null}
      <div className="ui-notice-text">{view.text.title && <strong data-part="title">{view.text.title}</strong>}<span data-part="text">{view.text.text}</span></div>
      {(main || dismissing) && (
        <div className="sdui-notice-actions">
          {main}
          {/* Dismiss: a second, quieter button after the main one (below it on a phone). It runs its command, and the
              page is asked for again. */}
          {dismissing && <button type="button" className="btn sm ghost" onClick={() => !page.inert && page.act(dismissing, view)}>{tx(dismiss?.label) || t('Dismiss')}</button>}
        </div>
      )}
    </div>
  )
}

function ButtonView({ view }: { view: ViewOf<'Button'> }) {
  const { variant, icon } = view.node.props || {}
  const page = usePage()
  // A television has no way to pick a file.
  if (page.tv && view.node.action?.type === 'upload') return null
  // The server's "ask for it" at the end of Search is the thing to do next once nothing was found.
  const lead = view.node.id === 'ask-for-it' && foundNothing(page.doc.root, new URLSearchParams(window.location.search).get('q'))
  return <Pressable view={view} className={'btn' + (variant === 'primary' || lead ? ' primary' : variant === 'ghost' ? ' ghost' : '')}>{sduiIcon(icon)} <span className="sdui-clamp" data-part="title" style={clamp(view.lines.title)}>{view.text.title}</span></Pressable>
}

function ImageView({ view }: { view: ViewOf<'Image'> }) {
  const page = usePage()
  const { image, aspect: asked, rounded, fit } = view.node.props || {}
  const src = picture(image)
  const [failed, setFailed] = useState(false)
  const aspect = (image?.aspect || asked || '16/9').replace('/', ' / ')
  const cls = 'sdui-image' + (rounded === false ? '' : ' rounded') + (fit === 'contain' ? ' contain' : '')
  const style = { aspectRatio: aspect, maxWidth: px(960, page.pt) }
  const body = src && !failed ? <img src={src} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)} /> : <span className="sdui-noart" aria-hidden="true">{sduiIcon('photo')}</span>
  if (view.node.action) return <Pressable view={view} className="sdui-image-link" label={view.label || t('Open')}><span className={cls} style={style}>{body}</span></Pressable>
  return <div {...drawn(view)} role={view.label ? 'img' : undefined} aria-label={view.label || undefined} aria-hidden={view.label ? undefined : true} className={cls} style={{ ...style, ...scopeStyle(view.node) }}>{body}</div>
}

function ListView({ view, depth }: { view: ViewOf<'List' | 'NumberedRow'>; depth: number }) {
  const page = usePage()
  const id = 'sdui-h-' + view.id
  const waiting = loading(view, page.busy(view.id))
  const p: ComponentProps['List'] = view.node.props || {}
  const rows = view.children.filter((c): c is ViewOf<'ListItem'> | CardDrawn => c.type === 'ListItem' || c.type === 'Card')
  const nodes = useMemo(() => view.node.children || [], [view.node.children])
  // Numbered by the number each title carries (its place, counted on across pages), or by its place in the list.
  const numberOf = (c: (typeof rows)[number], i: number) => (view.type === 'NumberedRow' ? c.node.props?.number || String(i + 1) : undefined)
  return (
    <section id={'sdui-in-' + view.id} {...drawn(view)} className={'sdui-list-section' + (p.dense === true ? ' dense' : '')} data-sdui-section={depth === 1 ? view.id : undefined} style={scopeStyle(view.node)}>
      <Heading view={view} id={id} />
      {view.state === 'deferred' && !page.failed(view.id) && <Near onNear={() => page.more(view.id)} />}
      <StateLine view={view} />
      {view.state !== 'empty' && (
        <ul className="sdui-list" aria-label={view.label || undefined} data-nav-group>
          {waiting ? Array.from({ length: 4 }, (_, k) => <li key={k} className="sdui-ph" aria-hidden="true"><i className="skel" /></li>) : (
            <ControlRows nodes={nodes}>{(shows) => rows.map((c, i) => shows(c.node) && <li key={c.id}><ListItemView view={c} number={numberOf(c, i)} /><ItemActions view={c} /></li>)}</ControlRows>
          )}
        </ul>
      )}
      {view.hasMore && !waiting && <Near more onNear={() => page.more(view.id)} />}
    </section>
  )
}

// A line of a list. A title's picture keeps its own shape at the row's height (a poster
// upright, a still wide, a cover square), with how far it was watched under it, and the
// title's badges (two at most) after its words (docs/SDUI.md, "Layout options").
const SHAPE_OF: Record<string, string> = { '2/3': 'poster', '16/9': 'wide', '1/1': 'square' }
const shapeOf = (image: PictureRef): string => SHAPE_OF[image.aspect || ''] ?? (image.kind === 'poster' ? 'poster' : '')

function ListItemView({ view, number }: { view: ViewOf<'ListItem'> | CardDrawn; number?: string }) {
  const p: ComponentProps['ListItem'] & Pick<ComponentProps['Card'], 'number'> = view.node.props || {}
  const { text, lines } = view
  const control = controlOf(view.node)
  const showing = useShown(view.node)
  if (!showing) return null
  const words = (
    <span className="sdui-row-text">
      <b className="sdui-clamp" data-part="title" style={clamp(lines.title)}>{text.title}</b>
      {text.subtitle && <span className="muted sdui-clamp" id={control ? 'sdui-about-' + view.id : undefined} data-part="subtitle" style={clamp(lines.subtitle)}>{text.subtitle}</span>}
    </span>
  )
  // A row with a control is a row of text beside the control (a control is never inside a button).
  if (control) {
    return (
      <div {...drawn(view)} data-acts={view.node.action ? '' : undefined} className={'sdui-row sdui-control-row' + (control.disabled ? ' off' : '')}>
        {p.icon ? <span className="sdui-row-ic" aria-hidden="true">{sduiIcon(p.icon)}</span> : null}
        {words}
        {text.trailing && <span className="muted sdui-row-end" id={'sdui-trail-' + view.id} data-part="trailing">{text.trailing}</span>}
        <ControlView control={control} label={text.title || t('Setting')} about={[text.subtitle && 'sdui-about-' + view.id, text.trailing && 'sdui-trail-' + view.id].filter(Boolean).join(' ') || undefined} action={view.node.action} focus={view.node} />
      </div>
    )
  }
  const { image, badges = [], progress = 0 } = p
  return (
    <Pressable view={view} className={'sdui-row' + (number ? ' numbered' : '') + (p.icon === 'warning' ? ' warns' : '')}>
      {number && <span className="sdui-row-num">{number}</span>}
      {image ? (
        <span className={'sdui-row-art' + (shapeOf(image) ? ' ' + shapeOf(image) : '')}>
          <Picture image={image} kind={p.kind} title={p.title} />
          {progress > 0 && <span className="sdui-row-progress" aria-hidden="true"><i style={{ width: Math.min(100, Math.round(progress * 100)) + '%' }} /></span>}
        </span>
      ) : p.icon ? <span className="sdui-row-ic" aria-hidden="true">{sduiIcon(p.icon)}</span> : null}
      {words}
      {badges.length > 0 && <span className="sdui-row-badges">{badges.slice(0, 2).map((b) => <span key={b} className="badge">{tx(b)}</span>)}</span>}
      {text.trailing && <span className="muted sdui-row-end" data-part="trailing">{text.trailing}</span>}
      {/* A chevron says "opens a page": a row that plays doesn't. */}
      {view.node.action && view.node.action.type !== 'play' && <span className="sdui-row-go" aria-hidden="true"><IconRight /></span>}
    </Pressable>
  )
}

function StackView({ view, depth }: { view: ViewOf<'Stack'>; depth: number }) {
  const page = usePage()
  const { direction, gap = 'm', align = 'stretch', wrap } = view.node.props || {}
  const row = direction === 'row'
  const style: CSSProperties = { gap: px(page.layout.spacing[gap] ?? 16, page.pt), alignItems: align === 'start' ? 'flex-start' : align === 'end' ? 'flex-end' : align, flexWrap: row && wrap !== false ? 'wrap' : undefined, ...scopeStyle(view.node) }
  return <div {...drawn(view)} className={'sdui-stack' + (row ? ' row-dir' : '')} style={style} data-nav-group={row || undefined} data-sdui-section={depth === 1 ? view.id : undefined}><Inside view={view} depth={depth} /></div>
}

const BREAKS = ['compact', 'medium', 'expanded', 'large']

function SplitView({ view, depth }: { view: ViewOf<'Split'>; depth: number }) {
  const page = usePage()
  const { stackBelow = 'medium', ratio = '1:1', gap = 'm' } = view.node.props || {}
  const ff = page.layout.formFactor
  const side = ff === 'tv' ? true : ff === 'phone' ? false : BREAKS.indexOf(page.layout.breakpoint) >= BREAKS.indexOf(stackBelow)
  const [a, b] = ratio.split(':')
  return (
    <div {...drawn(view)} className="sdui-split" data-sdui-section={depth === 1 ? view.id : undefined} style={{ gap: px(page.layout.spacing[gap] ?? 16, page.pt), gridTemplateColumns: side ? `minmax(0, ${a}fr) minmax(0, ${b}fr)` : 'minmax(0, 1fr)', ...scopeStyle(view.node) }}>
      {view.children.map((c) => <div key={c.id} className="sdui-stack"><Draw view={c} depth={depth + 1} /></div>)}
    </div>
  )
}

// ---------------------------------------------------------------- everything, by type

const Inside = ({ view, depth }: { view: View; depth: number }): ReactNode => view.children.map((c) => <Draw key={c.id} view={c} depth={depth + 1} />)

export function Draw({ view, depth }: { view: View; depth: number }): ReactNode {
  const page = usePage()
  switch (view.type) {
    case 'Page': return <Inside view={view} depth={depth - 1} />
    case 'Hero': return <HeroView view={view} />
    case 'Shelf': case 'Carousel': return <ShelfView view={view} depth={depth} />
    case 'Grid': return <GridView view={view} depth={depth} />
    case 'Card': return <CardView view={view} />
    case 'Tabs': case 'CrossBar': return <TabsView view={view} depth={depth} />
    case 'List': case 'NumberedRow': return <ListView view={view} depth={depth} />
    case 'ListItem': return <ListItemView view={view} />
    case 'WidgetGrid': return <WidgetGridView view={view} draw={(c) => <Draw view={c} depth={depth + 1} />} />
    case 'FilterBar': return <FilterBarView view={view} />
    case 'DetailHeader': return <DetailHeaderView view={view} />
    case 'SeasonList': return <SeasonListView view={view} />
    case 'TrackList': return <TrackListView view={view} />
    case 'Credits': return <CreditsView view={view} depth={depth} />
    case 'Banner': return <BannerView view={view} />
    case 'Text': return <TextView view={view} />
    case 'Notice': return <NoticeView view={view} />
    case 'QR': return <QrView view={view} />
    case 'Dock': return <DockView view={view} />
    case 'KeyLegend': return <ServerKeyLegend {...drawn(view)} entries={view.node.props?.entries || []} />
    case 'Divider': return <hr {...drawn(view)} className={'sdui-divider' + (view.node.props?.inset ? ' inset' : '')} />
    case 'Spacer': {
      const size = px(page.layout.spacing[view.node.props?.size || 'm'] ?? 16, page.pt)
      return <div {...drawn(view)} className="sdui-spacer" aria-hidden="true" style={{ height: size, width: size }} />
    }
    case 'Stack': return <StackView view={view} depth={depth} />
    case 'Split': return <SplitView view={view} depth={depth} />
    case 'Form': return <FormView view={view}><Inside view={view} depth={depth} /></FormView>
    case 'Button': return <>{depth === 1 && view.node.props?.icon === 'star' && <SearchSpot at={BeforeAsk} className="search-before-ask" />}<ButtonView view={view} /></>
    case 'Image': return <ImageView view={view} />
    case 'SearchBox': return <SearchBoxView view={view} />
    case 'NativeView': return (
      <section {...drawn(view)} className="sdui-stack" role="group" aria-label={view.label} data-sdui-section={depth === 1 ? view.id : undefined} style={scopeStyle(view.node)}>
        <Suspense fallback={<div className="loading-box" role="status" aria-label={t('Loading')}><div className="spinner" /></div>}>
          <Native node={view} view={view.node.props?.view || ''} inert={!!page.inert}><Inside view={view} depth={depth} /></Native>
        </Suspense>
      </section>
    )
    case 'TimeGrid': return <TimeGridView view={view} state={<StateLine view={view} />} picture={guidePicture} />
    case 'Code': return <><CodeView view={view} />{view.state === 'deferred' && !page.failed(view.id) && <Near onNear={() => page.more(view.id)} />}</>
    case 'Countdown': return <><CountdownView view={view} />{view.state === 'deferred' && !page.failed(view.id) && <Near onNear={() => page.more(view.id)} />}</>
    case 'Progress': return <ProgressView view={view} actions={<ActionButtons buttons={buttonsOf(view.node.props?.actions)} view={view} className="sdui-progress-actions" />} state={<><StateLine view={view} />{view.state === 'deferred' && !page.failed(view.id) && <Near onNear={() => page.more(view.id)} />}</>} />
    case 'LogView': return (
      <LogBox view={view} state={<><StateLine view={view} />{view.state === 'deferred' && !page.failed(view.id) && <Near onNear={() => page.more(view.id)} />}</>} />
    )
    case 'Table': return (
      <TableView view={view}
        actions={(row) => <ActionButtons buttons={buttonsOf(row.node.props?.actions)} view={row} className="sdui-item-actions" />}
        state={<><StateLine view={view} />{view.state === 'deferred' && !page.failed(view.id) && <Near onNear={() => page.more(view.id)} />}</>}
        next={view.hasMore && <Near more onNear={() => page.more(view.id)} />} />
    )
    case 'LogLine': case 'TableRow': return null
    // Drawn by what holds them: a list of songs, a strip of tabs, a board of widgets, a schedule.
    case 'Track': case 'Tab': case 'Widget': case 'TimeRow': case 'TimeSlot': return null
    // The app's frame is drawn around the page, never inside it.
    case 'Frame': return null
    // A kind this app doesn't know (a newer server's) draws nothing, rather than breaking the page.
    default: view satisfies never; return null
  }
}

export function Sections({ views }: { views: View[] }) {
  return <>{views.map((v) => <Fragment key={v.id}><Draw view={v} depth={1} /></Fragment>)}</>
}
