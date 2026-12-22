// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { getLogSummary, type FolderSpace } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'

// Where the server keeps what is its own, and how much room is left there.

/** The data folder, and the folders kept outside it: what is inside goes with it. */
function places(folders: FolderSpace[]): FolderSpace[] {
  const data = folders.find((f) => f.role === 'data')
  return folders.filter((f) => f === data || !data || !/^[\\/]/.test(f.path.startsWith(data.path) ? f.path.slice(data.path.length) : ''))
}

export function DataFolder() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getLogSummary(http))
  return (
    <>
      <PageHead title={t('Data folder')} desc={t('Where this server keeps everything that’s its own. Your media stays in its libraries’ folders.')} />
      {!value ? failed ? <LoadFailed what={t('Data folder')} why={why(failed)} retry={reload} /> : <Spinner />
        : <Section>{places(value.folders).map((f) => <Place key={f.role + f.path} folder={f} />)}</Section>}
    </>
  )
}

function Place({ folder }: { folder: FolderSpace }) {
  const data = folder.role === 'data'
  return (
    <Row label={data ? t('Data folder') : folder.role === 'logs' ? t('Logs') : t('Kept apart')} desc={<>
      {data ? t('Your libraries’ details, accounts, settings and artwork, with the logs unless they’re kept apart.') : t('Outside the data folder, as chosen in the settings file or when the server starts.')}
      <span className="app-paths"><bdi>{folder.path}</bdi></span>
      <bdi>{folder.free !== undefined && folder.total !== undefined
        ? t('{free} free of {total}', { free: fileSizeText(folder.free), total: fileSizeText(folder.total) })
        : t('The room left there isn’t known.')}</bdi>
    </>} />
  )
}
