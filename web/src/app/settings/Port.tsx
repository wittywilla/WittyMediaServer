// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef, useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changePort, getNetwork, restartServer, type Network } from '../api/client.generated'
import { focusInvalid, useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Section, Spinner } from '../ui/parts'
import { why } from '../words'

// The port browsers and apps reach the server on. A new one goes in config.toml and takes effect when the server starts
// again, which an administrator can do from here.

/** The port this page was opened on: what the address says, or the scheme's own. */
const pagePort = () => Number(location.port) || (location.protocol === 'https:' ? 443 : 80)

export function Port() {
  const { http } = useSession()
  const { value: network, failed, reload } = useReload(() => getNetwork(http))
  if (failed && !network) return <Section title={t('Network')}><LoadFailed what={t('The port')} why={why(failed)} retry={reload} /></Section>
  if (!network) return <Section title={t('Network')}><Spinner /></Section>
  return <PortForm network={network} changed={reload} />
}

function PortForm({ network, changed }: { network: Network; changed: () => void }) {
  const { http } = useSession()
  const [port, setPort] = useState(String(network.nextPort))
  const [problem, setProblem] = useState('')
  const [busy, setBusy] = useState(false)
  const [restarting, setRestarting] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const fixed = network.setBy === 'command'
  const waiting = network.nextPort !== network.port

  const save = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const n = Number(port)
    if (!/^[0-9]{1,5}$/.test(port) || n < 1 || n > 65535) { setProblem(t('A port is a number from 1 to 65535.')); focusInvalid(form.current); return }
    setBusy(true); setProblem('')
    try {
      await changePort(http, { port: n })
      changed()
      toast(n === network.port ? t('The port stays {port}', { port: String(n) }) : t('Saved. Restart the server to use port {port}.', { port: String(n) }))
    } catch (err) { setProblem(why(err)); focusInvalid(form.current) } finally { setBusy(false) }
  }

  const restart = async () => {
    const ok = await ask({
      title: t('Restart the server?'),
      body: t('Everyone using it loses it for a few seconds, and what’s playing stops. It comes back on port {port}.', { port: String(network.nextPort) }),
      confirm: t('Restart'),
    })
    if (!ok) return
    try { await restartServer(http) } catch (err) { toast(why(err), { tone: 'danger' }); return }
    setRestarting(true)
    // Opened on the server's own port: follow it to the new one. Through anything else, such as a proxy, the address
    // stays as it is, and whoever set that up points it at the new port.
    if (pagePort() === network.port) {
      const next = new URL(location.href)
      next.port = String(network.nextPort)
      setTimeout(() => location.assign(next.href), 4000)
    }
  }

  return (
    <Section title={t('Network')} desc={t('The port browsers and apps reach this server on.')}>
      <form ref={form} className="set-row stack" noValidate onSubmit={save}>
        <Field label={t('Port')} error={problem}
          hint={fixed ? t('Set when the server starts, by a flag or a variable. Change it there.') : t('From 1 to 65535. 9797 is the usual one. It takes effect when the server starts again.')}>
          <Input inputMode="numeric" value={port} disabled={fixed} maxLength={5} autoComplete="off" onChange={(e) => setPort(e.target.value.replace(/\D/g, ''))} />
        </Field>
        {!fixed && <div className="app-actions"><Button type="submit" busy={busy} disabled={port === String(network.nextPort)}>{t('Save')}</Button></div>}
      </form>
      {waiting && (
        <div className="set-row" role="status">
          <p>{restarting ? t('Restarting… This page moves to port {port} in a moment.', { port: String(network.nextPort) }) : t('The server answers on port {now} until it starts again; then on {next}.', { now: String(network.port), next: String(network.nextPort) })}</p>
          {!restarting && <Button onClick={() => void restart()}>{t('Restart now')}</Button>}
        </div>
      )}
    </Section>
  )
}
