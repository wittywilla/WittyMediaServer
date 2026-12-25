// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Converting the files of a library ahead of time.
import { useState } from 'react'
import { t, tk, tn } from '../../../i18n'
import { Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import {
  getConversionOptions, getConversionSettings, listConversionLibraries, setConversionRule,
  type ConversionLibrary, type ConversionOptions,
} from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { useHashTarget, useLeaveGuard } from '../form'
import { ruleChanged, ruleOf } from './convertModel'
import { Recipe } from './Recipe'
import { Leftovers, TryOneFile, WholeLibrary } from './Runs'
import { RunSettings, TurnOn } from './RunSettings'
import { TranscodeManager } from './TranscodeManager'
import './server.css'
import { sentenceLink } from '../../../ui/sentenceLink'

export function LibraryTranscoding() {
  const { http } = useSession()
  const options = useReload(() => getConversionOptions(http))
  const settings = useReload(() => getConversionSettings(http))
  const libraries = useReload(() => listConversionLibraries(http))
  const [chosen, setChosen] = useState('')
  const ready = !!options.value && !!settings.value && !!libraries.value
  useHashTarget(ready)
  const head = <PageHead title={t('Converting your library')} desc={<>{sentenceLink(tk('Converts the files of a library ahead of time, so that they play everywhere or take less room. What happens while someone watches is under {link}.'), "/settings/transcoding", tk('Converting while you watch'))}</>} />
  const failed = options.failed ?? settings.failed ?? libraries.failed
  if (!options.value || !settings.value || !libraries.value) {
    return <>{head}{failed ? <LoadFailed what={t('Converting your library')} why={why(failed)} retry={() => { options.reload(); settings.reload(); libraries.reload() }} /> : <Spinner />}</>
  }
  const list = libraries.value.libraries
  const lib = list.find((l) => l.id === chosen) ?? list[0]
  const saved = (l: ConversionLibrary) => libraries.set({ libraries: list.map((x) => (x.id === l.id ? l : x)) })
  return (
    <>
      {head}
      {settings.value.enabled
        ? <RunSettings settings={settings.value} cores={options.value.capabilities.cores} onChange={(s) => settings.set(s)} />
        : <TurnOn onChange={(s) => settings.set(s)} />}
      {!lib ? <p className="srv-muted">{t('No library holds video files to convert.')}</p> : (
        <>
          <Section title={t('Choose a library')} desc={t('Each library has its own recipe.')}>
            <Row label={t('Library')} desc={tn('{count} title with a file', '{count} titles with a file', lib.items)}>
              <Select value={lib.id} options={list.map((l) => ({ value: l.id, label: l.name }))} onChange={(e) => setChosen(e.target.value)} />
            </Row>
          </Section>
          <Library key={lib.id} lib={lib} options={options.value} enabled={settings.value.enabled} onSaved={saved} />
        </>
      )}
      <TranscodeManager />
    </>
  )
}

const OUTPUTS = () => [
  { value: 'keep', title: t('Keep the original'), text: t('The new file takes its place. The old one moves to a hidden folder beside it.') },
  { value: 'replace', title: t('Replace the original'), text: t('The old file is deleted once the new one is checked. This asks for your password.') },
  { value: 'beside', title: t('Write it beside the original'), text: t('The old file stays in use, and the new one is written next to it.') },
]

function Library({ lib, options, enabled, onSaved }: { lib: ConversionLibrary; options: ConversionOptions; enabled: boolean; onSaved: (l: ConversionLibrary) => void }) {
  const { http } = useSession()
  const [rule, setRule] = useState(() => ruleOf(lib))
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const [finished, setFinished] = useState(0)
  const dirty = ruleChanged(rule, lib)
  useLeaveGuard(dirty)
  const save = async () => {
    setBusy(true); setFailure('')
    try {
      // Replacing originals answers confirm_needed, and the app asks for the password.
      const now = await setConversionRule(http, lib.id, rule)
      setRule(ruleOf(now)); onSaved(now); toast(t('Saved'))
    } catch (e) { setFailure(why(e)) } finally { setBusy(false) }
  }
  return (
    <>
      <Section id="conversion-library" title={t('What should the files become?')} desc={t('Pick the one that sounds like what you want. The details under each one say exactly what it does.')}>
        <div className="srv-cards" role="radiogroup" aria-label={t('What the files should become')}>
          {options.presets.map((p) => (
            <div key={p.id} className={'srv-card' + (rule.policy.preset === p.id ? ' on' : '')}>
              <div>
                <label className="srv-check">
                  <input type="radio" name={'preset-' + lib.id} checked={rule.policy.preset === p.id} onChange={() => setRule({ ...rule, policy: p.policy })} />
                  <span><b>{p.name}</b><span className="srv-muted">{p.summary}</span></span>
                </label>
                <details><summary>{t('What this does')}</summary><ul>{p.details.map((d) => <li key={d}>{d}</li>)}</ul><p className="srv-muted">{t('Cost.')} {p.cost}</p></details>
              </div>
            </div>
          ))}
        </div>
        {rule.policy.preset === 'custom' && <p className="srv-muted" role="status">{t('Your own recipe: choosing one above goes back to it.')}</p>}
        <Recipe policy={rule.policy} can={options.capabilities} onChange={(policy) => setRule({ ...rule, policy })} />
      </Section>
      <Section id="conversion-old" title={t('What happens to the old file?')}>
        <div className="srv-cards" role="radiogroup" aria-label={t('What happens to the old file')}>
          {OUTPUTS().filter((o) => options.outputs.includes(o.value)).map((o) => (
            <label key={o.value} className={'srv-card' + (rule.output === o.value ? ' on' : '')}>
              <input type="radio" name={'output-' + lib.id} checked={rule.output === o.value} onChange={() => setRule({ ...rule, output: o.value })} />
              <span><b>{o.title}</b><span className="srv-muted">{o.text}</span></span>
            </label>
          ))}
        </div>
        <Row label={t('This library is read-only')} desc={t('Nothing the server does may change this library’s files. Previews and checks still work.')}>
          <Switch label={t('This library is read-only')} checked={rule.readOnly} onChange={(readOnly) => setRule({ ...rule, readOnly })} />
        </Row>
        <Row label={t('Convert new files by themselves')} desc={t('When a scan finds a new or changed file, it is converted with this recipe once it has stopped changing. Files already here are left alone.')}>
          <Switch label={t('Convert new files by themselves')} checked={rule.auto} onChange={(auto) => setRule({ ...rule, auto })} />
        </Row>
        {!options.saveMetadata && (
          <Row label={t('Allow conversions in this library')} desc={t('This server keeps metadata out of media folders, so nothing is written here unless you say so.')}>
            <Switch label={t('Allow conversions in this library')} checked={rule.allowWrites} onChange={(allowWrites) => setRule({ ...rule, allowWrites })} />
          </Row>
        )}
        {lib.blocked && <p className="set-note bad">{lib.blocked}</p>}
      </Section>
      {failure && <div className="error" role="alert">{failure}</div>}
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setRule(ruleOf(lib)); setFailure('') }} />
      <TryOneFile lib={lib} rule={rule} />
      <WholeLibrary lib={lib} rule={rule} enabled={enabled} dirty={dirty} onFinished={() => setFinished((n) => n + 1)} />
      <Leftovers lib={lib} finished={finished} />
    </>
  )
}
