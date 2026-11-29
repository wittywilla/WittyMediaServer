Changed
- **4K on a small server is converted to 720p** (#848). Decoding 4K HEVC 10-bit alone takes most of two processors,
  so at 1080p even the fastest setting made only 0.9 seconds of film a second, in normal playback and on WittyTV; at
  720p it keeps up. A graphics chip passed to the container (`/dev/dri`) still converts 4K at 1080p.
