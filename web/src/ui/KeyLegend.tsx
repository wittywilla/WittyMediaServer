// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useLayoutEffect, useRef } from 'react'
import { keyGlyph, legend, type ServerKey } from './inputModel'
import { useInput } from './useInput'
import { HELP_EVENT } from './KeyHelp.event'
import { useTvMode } from '../tvmode/mode'
import { IconInfo, IconClose } from '../icons'
import { t, tk, tx } from '../i18n'
import { toast } from './Toast'
import { useKeyLegendShown } from './keyLegendPref'
import '../sdui/guide.css'

// A remote's colour keys: drawn as a filled cap with the colour's name in it (colour alone tells too little), and
// what the key does beside it. A page names them by colour, whatever comes before the word.
const COLOURS: Record<string, string> = { red: tk('Red'), green: tk('Green'), yellow: tk('Yellow'), blue: tk('Blue') }
const colourOf = (action: string) => /(red|green|yellow|blue)$/.exec(action.toLowerCase())?.[1]
// Keys a page may name that the input table has no glyph for yet.
const NAMED: Record<string, string> = { info: tk('Info') }

// One line of hints, the most important first. When the line would lose a hint it is first drawn tighter
// (data-tight: smaller caps and gaps, sdui/guide.css), then without the keys everyone knows (data-tight="2"); what
// still doesn't fit goes whole, from the end.
function useTight(deps: string) {
  const list = useRef<HTMLUListElement | null>(null)
  useLayoutEffect(() => {
    const ul = list.current
    if (!ul) return
    const fit = () => {
      const wraps = () => {
        const items = Array.from(ul.children as HTMLCollectionOf<HTMLElement>).filter((i) => i.offsetParent)
        return items.length > 1 && items[items.length - 1].offsetTop > items[0].offsetTop + 1
      }
      ul.removeAttribute('data-tight')
      if (!wraps()) return
      ul.setAttribute('data-tight', '')
      if (wraps()) ul.setAttribute('data-tight', '2')
    }
    fit()
    if (typeof ResizeObserver === 'undefined') return
    const seen = new ResizeObserver(fit)
    seen.observe(ul)
    return () => seen.disconnect()
  }, [deps])
  return list
}

// The key legend: what each key, button or remote key does here, drawn for the input in use and hidden when there
// is none (touch only). It sits in a screen's Dock. docs/plans/DESIGN-2.md section 3.
//
// TV mode (the owner's rule): a computer's keyboard shortcuts are never shown on a television, and the remote's or a
// pad's keys aren't a bar along the screen either. They are in the Keys dialog, opened by one button (KeyInfoButton)
// a remote reaches; Back closes it. The keys themselves keep working.
//
// A person can hide it (its Hide button, the Keys dialog's switch, or Settings, Appearance): then it isn't drawn at
// all, for them on every device, and the keys still work. The Keys dialog (?) still lists them.
export function KeyLegend({ scope = 'screen', className }: { scope?: 'screen' | 'list'; className?: string }) {
  const { kind, family } = useInput()
  const tv = useTvMode()
  const [shown, setShown] = useKeyLegendShown()
  if (tv) return <KeyInfoButton className={className} />
  if (!shown) return null
  // Options is hinted only while a remote is in use: a mouse, a keyboard and a pad have their own ways to it.
  const items = legend(kind, family, { scope }).filter((i) => i.action !== 'options' || kind === 'remote')
  if (!items.length) return null
  return (
    <ul className={'key-legend' + (className ? ' ' + className : '')} aria-label={t('Keys')} data-nav-skip>
      {items.map((i) => (
        <li key={i.action}><kbd>{tx(i.glyph)}</kbd><span>{tx(i.label)}</span></li>
      ))}
      <li className="key-legend-hide">
        <HideKeys hide={() => hideKeys(setShown)} />
      </li>
    </ul>
  )
}

// The keys a server-driven page sends with its Dock: the same words on every app, each with the key, button or remote key
// of what is in the person's hand. A television never shows a keyboard's. Hidden as the app's own legend is. It is a
// hint for the eye (assistive technology has its own words for keys), so only its Hide button is announced.
export function ServerKeyLegend({ entries: said, ...data }: { entries: { action: ServerKey; label: string }[] } & Record<`data-${string}`, string | undefined>) {
  const { kind, family } = useInput()
  const tv = useTvMode()
  const [shown, setShown] = useKeyLegendShown()
  const input = kind === 'pad' ? 'pad' : tv || kind === 'remote' ? 'remote' : 'keys'
  // Only a remote has colour keys, and Options and Info are hinted only while one is in use.
  const entries = input === 'remote' ? said : said.filter((e) => !colourOf(e.action) && e.action !== 'options' && e.action !== 'info')
  const list = useTight(entries.map((e) => e.action + e.label).join('|') + input + family + shown)
  if (!shown || !entries.length) return null
  return (
    <div className="key-legend sdui-legend" {...data}>
      <ul ref={list} className="key-legend" aria-hidden="true">
        {entries.map((e) => {
          // A key named for what it does (a remote's Back, for "Back") is said once, not "Back Back".
          const colour = colourOf(e.action), label = tx(e.label)
          const basic = e.action === 'select' || e.action === 'back' ? '' : undefined
          if (colour) return <li key={e.action}><kbd data-colour={colour}>{tx(COLOURS[colour])}</kbd><span data-key>{label}</span></li>
          const key = tx(keyGlyph(e.action, input, family) || NAMED[e.action] || '')
          // Nothing to press on the device in use: neither cap nor word.
          if (!key) return null
          return <li key={e.action} data-basic={basic}><kbd>{key}</kbd>{key.trim().toLowerCase() !== label.trim().toLowerCase() && <span data-key>{label}</span>}</li>
        })}
      </ul>
      {!tv && <HideKeys hide={() => hideKeys(setShown)} />}
    </div>
  )
}

function hideKeys(setShown: (on: boolean) => Promise<void>) {
  setShown(false).catch(() => toast(t('Could not save that'), { tone: 'danger' }))
  toast(t('Keys hidden. Show them again with ? or in Settings, Appearance.'))
}

const HideKeys = ({ hide }: { hide: () => void }) => (
  <button type="button" className="key-legend-hide-btn" data-nav-skip onClick={hide} aria-label={t('Hide the keys')} title={t('Hide the keys')}>
    <IconClose size={16} />
  </button>
)

// The one button a TV shows for the keys: it opens the Keys dialog (ui/KeyHelp.tsx) with the remote's or the pad's.
export function KeyInfoButton({ className }: { className?: string }) {
  return (
    <button type="button" className={'key-info-btn' + (className ? ' ' + className : '')} onClick={() => window.dispatchEvent(new Event(HELP_EVENT))} aria-haspopup="dialog">
      <IconInfo size={20} /><span>{t('Keys')}</span>
    </button>
  )
}
