// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import type { SearchEntry } from '../form'

export const HEALTH_SECTIONS: Record<string, { title: () => string; desc: () => string; none: () => string }> = {
  missing: { title: () => t('Files that have gone'), desc: () => t('Titles whose files aren’t where they were. Scan the library once the drive is back, or forget them if they are gone for good.'), none: () => t('Every file is where it was.') },
  unmatched: { title: () => t('No match'), desc: () => t('Titles the server couldn’t find online, so they have no poster or plot.'), none: () => t('Every title has a match.') },
  ratings: { title: () => t('Age ratings nobody knows'), desc: () => t('Titles whose age rating isn’t one the server knows. People with an age limit don’t see them until you choose another.'), none: () => t('Every age rating is known.') },
  duplicates: { title: () => t('Possible duplicates'), desc: () => t('The same movie more than once in a library, one episode in two files, or one show in two folders. Copies of a movie can be kept as versions of it.'), none: () => t('Nothing is listed twice.') },
  names: { title: () => t('Odd file names'), desc: () => t('Names the scan couldn’t read well. Naming rules can read them; the file itself is never renamed.'), none: () => t('Every name could be read.') },
  nfo: { title: () => t('NFO files that can’t be read'), desc: () => t('Files beside your media with a mistake in them, so they are ignored. Nothing here changes them. Checking reads every one, so it is done when you ask.'), none: () => t('Every NFO file that was checked can be read.') },
  artwork: { title: () => t('No artwork'), desc: () => t('Movies and shows with no poster. Fetch their details again, or match them first.'), none: () => t('Every movie and show has a poster.') },
  unreadable: { title: () => t('Files that can’t be read'), desc: () => t('Video files whose details couldn’t be read when scanned, so they may not play.'), none: () => t('Every video file could be read.') },
  modules: { title: () => t('Modules that aren’t working'), desc: () => t('Modules that are damaged, didn’t start, were stopped by the server or need an update to run.'), none: () => t('Every module that is on is working.') },
  endsearly: { title: () => t('Files that end early'), desc: () => t('Video files whose picture stops before the length they give, usually a copy that was cut off.'), none: () => t('Every video file plays to the end it gives.') },
}

export const healthEntries: SearchEntry[] = Object.entries(HEALTH_SECTIONS).map(([id, s]) => ({ page: 'library-health', id: 'health-' + id, title: s.title, desc: s.desc }))
