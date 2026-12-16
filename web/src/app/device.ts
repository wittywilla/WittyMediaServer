// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// What this browser is called in the list of devices that are signed in, such as "Firefox on Windows". The raw user agent
// is never sent: it says more than a list of devices needs, and is not fit to read.

// Order matters: most browsers also say they are Chrome or Safari, so the more specific names come first.
const BROWSERS: [RegExp, string][] = [
  [/\b(?:Edg|EdgA|EdgiOS|Edge)\//, 'Edge'],
  [/\b(?:OPR|OPT|Opera)\//, 'Opera'],
  [/\bVivaldi\//, 'Vivaldi'],
  [/\bSamsungBrowser\//, 'Samsung Internet'],
  [/\b(?:Firefox|FxiOS)\//, 'Firefox'],
  [/\b(?:Chrome|CriOS|Chromium)\//, 'Chrome'],
  [/\bSafari\//, 'Safari'],
]

// iPhone and iPad come before macOS: an iPad can say it is a Mac. Android before Linux, for the same reason.
const SYSTEMS: [RegExp, string][] = [
  [/\b(?:iPhone|iPod)\b/, 'iPhone'],
  [/\biPad\b/, 'iPad'],
  [/\bAndroid\b/, 'Android'],
  [/\bCrOS\b/, 'ChromeOS'],
  [/\bWindows\b/, 'Windows'],
  [/\b(?:Macintosh|Mac OS X)\b/, 'macOS'],
  [/\bFreeBSD\b/, 'FreeBSD'],
  [/\b(?:Linux|X11)\b/, 'Linux'],
]

/** A short name for the browser and system in a user agent, cut to `limit` characters. */
export function deviceName(userAgent: string, limit: number): string {
  const browser = BROWSERS.find(([pattern]) => pattern.test(userAgent))?.[1]
  const system = SYSTEMS.find(([pattern]) => pattern.test(userAgent))?.[1]
  const name = browser && system ? `${browser} on ${system}` : browser || system || 'Browser'
  // By characters a person sees, so a cut never lands inside one.
  return Array.from(name).slice(0, Math.max(1, limit)).join('').trim() || 'Browser'
}
