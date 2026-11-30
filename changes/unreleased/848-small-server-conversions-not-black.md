Fixed
- **Videos a small server converts no longer go black when it falls behind** (#848). On a NAS with 2 to 4
  processors and no graphics chip, a video the browser can't play as it is (HEVC in Firefox, for one) was converted
  with the slower setting first; when that fell behind, the player moved to a smaller picture by starting a new
  stream, and the screen was black for 7 to 10 seconds while it started (measured on 1080p HEVC 10-bit at 2
  processors). Now a small server converts with the faster setting from the start, as WittyTV already did there; a
  step down to a smaller picture keeps the last picture on the screen until the new one comes; and the stream it
  stepped down from stops at once, so a viewer never has two conversions of one film going. Closing the tab stops
  its conversion within a few seconds too, rather than a couple of minutes later; reloading the page, or opening the
  same film again, keeps it.
