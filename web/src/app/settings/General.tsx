// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { languageLabel, t, tk, language } from '../../i18n'
import { readChoice } from '../../i18n/formats'
import { RegionForm } from '../language/RegionForm'
import { UI_LANGUAGES } from '../../languages'
import { Button, LinkButton } from '../../ui/Button'
import { WebLink } from '../../components/WebLink'
import { DEFAULT_NAME } from '../../brandName'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { Dialog, ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeSettings, getRatings, getSettings, LIMITS, type Settings, type SettingsChange } from '../api/client.generated'
import { useChanges } from '../events'
import { focusInvalid, useReload } from '../forms'
import { useSession } from '../session'
import { Brand, BrandMark, LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { useTvPart } from '../tv/OnAComputer'
import { NameDialog } from './NameDialog'
import { why } from '../words'
import { sentenceLink } from '../../ui/sentenceLink'
import { regionName } from '../edit/regions'

// The settings the save bar keeps. The parents' PIN is set on its own.
const KEPT = ['adultsManageKids', 'signInScreen', 'profilesAway', 'pairingPin', 'ratingCountry', 'uiLanguage'] as const
const sameRegion = (a: Settings, b: Settings) => JSON.stringify(readChoice(a.region)) === JSON.stringify(readChoice(b.region))
const same = (a: Settings, b: Settings) => KEPT.every((k) => a[k] === b[k]) && sameRegion(a, b)

// Each language as its own speakers write it, so that anyone finds theirs whatever language the page is in.
const ownName = (code: string) => new Intl.DisplayNames([code], { type: 'language' }).of(code) ?? code

// What the whole server is called, and who looks after the kids' accounts. Changes are kept with the save bar, as the old
// app does for settings that several fields make up.
export function General() {
  const { http, refresh, server } = useSession()
  const { value: saved, failed, reload } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const ratings = useReload(() => getRatings(http))
  const [naming, setNaming] = useState(false)
  const nameInstead = useTvPart('appearance.brand')
  const [draft, setDraft] = useState<Settings | null>(null)
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const was = useRef<Settings | null>(null)
  const form = useRef<HTMLFormElement>(null)

  // What the server says replaces the draft, unless the person is in the middle of changing it.
  useEffect(() => {
    if (!saved) return
    const before = was.current
    was.current = saved
    setDraft((d) => (!d || !before || same(d, before) ? saved : { ...d, parentsPinSet: saved.parentsPinSet }))
  }, [saved])

  if (failed && !saved) return <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
  if (!saved || !draft) return <Spinner />
  const dirty = !same(draft, saved)

  const save = async () => {
    setFailure('')
    // Only what changed goes: the server keeps the rest as it is.
    const change: SettingsChange = {}
    if (draft.adultsManageKids !== saved.adultsManageKids) change.adultsManageKids = draft.adultsManageKids
    if (draft.signInScreen !== saved.signInScreen) change.signInScreen = draft.signInScreen
    if (draft.profilesAway !== saved.profilesAway) change.profilesAway = draft.profilesAway
    if (draft.pairingPin !== saved.pairingPin) change.pairingPin = draft.pairingPin
    if (draft.ratingCountry !== saved.ratingCountry) change.ratingCountry = draft.ratingCountry
    if (draft.uiLanguage !== saved.uiLanguage) change.uiLanguage = draft.uiLanguage
    if (!sameRegion(draft, saved)) change.region = draft.region
    setBusy(true)
    try {
      const now = await changeSettings(http, change)
      was.current = now
      setDraft(now)
      reload()
      await refresh()
      toast(t('Settings saved'))
    } catch (e) {
      setFailure(why(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    // A form, so that Enter saves it. The port is a form of its own, beside it: forms can't hold forms.
    <>
      <form ref={form} noValidate onSubmit={(e) => { e.preventDefault(); if (dirty && !busy) void save() }}>
        <PageHead title={t('General')} desc={t('What this server is called, who looks after the kids’ accounts, and its port.')} />
        <Section>
          <Row label={t('Server name')} desc={t('What everyone sees at the top of every page, in its colors, with its badge.')}>
            <span className="app-name-shown"><BrandMark server={server} /><Brand server={server} /></span>
            <Button size="sm" onClick={() => setNaming(true)}>{t('Change')}</Button>
            {naming && (nameInstead ? nameInstead(() => setNaming(false)) : <NameDialog saved={saved} close={() => setNaming(false)} />)}
          </Row>
          <Row label={t('Language')} desc={t('What devices show, the sign-in page too, until someone chooses their own there. Titles stay as your files and sources give them.')}>
            <Select aria-label={t('Language')} value={draft.uiLanguage} onChange={(e) => setDraft({ ...draft, uiLanguage: e.target.value })}
              options={[{ value: '', label: t('Each device’s own') }, ...UI_LANGUAGES.map((code) => ({ value: code, label: languageLabel(code, ownName(code)) }))]} />
          </Row>
          <Row label={t('Adults look after the kids’ accounts')} desc={t('Adults without limits can add, change and remove the kids’ accounts. Off, only administrators can.')}>
            <Switch label={t('Adults look after the kids’ accounts')} checked={draft.adultsManageKids} onChange={(v) => setDraft({ ...draft, adultsManageKids: v })} />
          </Row>
        </Section>
        <Section title={t('Usual region')} desc={t('How dates, times and numbers are written for people who haven’t chosen their own.')}>
          <div className="app-pad"><RegionForm house={{ value: readChoice(draft.region), change: (region) => setDraft({ ...draft, region }) }} /></div>
        </Section>
        <Section title={t('Parents’ PIN')} desc={<>{sentenceLink(tk('How people sign in is under {link}.'), "/settings/security", tk('Sign-in and security'))}</>}>
          <ParentsPin set={saved.parentsPinSet} changed={reload} />
        </Section>
        <Section title={t('Age ratings')}>
          <Row label={t('Country')} desc={t('Whose age ratings titles are given, and how letters such as M are read. Age limits go by them.')}>
            <Select aria-label={t('Country')} value={draft.ratingCountry} disabled={!ratings.value} onChange={(e) => setDraft({ ...draft, ratingCountry: e.target.value })}
              options={(ratings.value?.countries ?? [{ code: draft.ratingCountry, name: draft.ratingCountry }]).map((c) => ({ value: c.code, label: countryName(c) })).sort((a, b) => a.label.localeCompare(b.label))} />
          </Row>
        </Section>
        {failure && <div className="error" role="alert">{failure}</div>}
        <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setDraft(saved); setFailure('') }} />
      </form>
    </>
  )
}

// A country in the language the page is in, or as the server names it.
function countryName(c: { code: string; name: string }): string {
  const here = regionName(c.code, language())
  return here === c.code ? c.name : here
}

// The parents' PIN: it lets a child's account that's kept on its device be left. It's never shown, only set or taken away.
function ParentsPin({ set, changed }: { set: boolean; changed: () => void }) {
  const { http } = useSession()
  const [open, setOpen] = useState(false)
  const remove = async () => {
    if (!await ask({ title: t('Take the parents’ PIN away?'), body: t('Kids’ accounts kept on their devices can then be left by anyone.'), confirm: t('Take it away'), danger: true })) return
    try { await changeSettings(http, { parentsPin: '' }); changed(); toast(t('The parents’ PIN is gone')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Row label={t('Parents’ PIN')} desc={set ? t('Set. It lets a parent leave a kid’s account that’s kept on its device.') : t('Not set. Without one, a kid’s account can be left by anyone.')}>
      <Button size="sm" onClick={() => setOpen(true)}>{set ? t('Change') : t('Set a PIN')}</Button>
      {set && <Button size="sm" onClick={() => void remove()}>{t('Take it away')}</Button>}
      {open && <PinDialog close={() => setOpen(false)} done={changed} />}
    </Row>
  )
}

function PinDialog({ close, done }: { close: () => void; done: () => void }) {
  const { http } = useSession()
  const [pin, setPin] = useState('')
  const [again, setAgain] = useState('')
  const [problems, setProblems] = useState<{ pin?: string; again?: string }>({})
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const found: { pin?: string; again?: string } = {}
    if (!/^[0-9]{4,12}$/.test(pin)) found.pin = t('The PIN is four to twelve digits.')
    else if (again !== pin) found.again = t('The two PINs aren’t the same.')
    setProblems(found)
    if (found.pin || found.again) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      await changeSettings(http, { parentsPin: pin })
      setPin(''); setAgain('')
      done(); close(); toast(t('The parents’ PIN is set'))
    } catch (err) {
      setProblems({ pin: why(err) })
      setBusy(false)
      focusInvalid(form.current)
    }
  }
  const digits = (v: string) => v.replace(/\D/g, '')
  return (
    <Dialog title={t('Parents’ PIN')} size="sm" onClose={close}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('PIN')} required hint={t('Four to twelve digits.')} error={problems.pin}>
          <Input type="password" inputMode="numeric" value={pin} onChange={(e) => setPin(digits(e.target.value))} maxLength={LIMITS.SettingsChange.parentsPin.maxLength} autoComplete="new-password" />
        </Field>
        <Field label={t('The same PIN again')} required error={problems.again}>
          <Input type="password" inputMode="numeric" value={again} onChange={(e) => setAgain(digits(e.target.value))} maxLength={LIMITS.SettingsChange.parentsPin.maxLength} autoComplete="new-password" />
        </Field>
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
        </div>
      </form>
    </Dialog>
  )
}

// What this server is, as it says itself.
export function About() {
  const { server } = useSession()
  return (
    <>
      <PageHead title={t('About')} />
      <Section>
        <dl className="app-facts">
          <div><dt>{t('Server name')}</dt><dd><Brand server={server} /></dd></div>
          <div><dt>{t('Software')}</dt><dd>{DEFAULT_NAME}</dd></div>
          <div><dt>{t('Version')}</dt><dd className="mono">{server.version ?? '–'}</dd></div>
          <div><dt>{t('API version')}</dt><dd className="mono">{server.api}</dd></div>
        </dl>
      </Section>
      {/* The license notice stays whatever the server is called. */}
      <Section id="licenses" title={t('License')} desc={t('WittyMediaServer is free software under the GNU Affero General Public License version 3.0 or later. It comes with no warranty.')}>
        <p className="muted"><bdi>Copyright (C) 2026 WittyWilla and contributors</bdi></p>
        <div className="panel-actions">
          <WebLink className="btn" href="https://github.com/wittywilla/WittyMediaServer">{t('Source code')}</WebLink>
          <WebLink className="btn" href="https://www.gnu.org/licenses/agpl-3.0.html">{t('Read the license')}</WebLink>
          <LinkButton to="/settings/licenses">{t('Open-source licenses')}</LinkButton>
          <LinkButton to="/settings/legal">{t('Legal')}</LinkButton>
        </div>
      </Section>
    </>
  )
}
