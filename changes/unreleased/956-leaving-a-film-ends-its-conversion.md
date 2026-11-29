Fixed
- **Leaving a film ends its conversion, and a film sped up on a small server keeps up.** Closing a converted
  film's tab, or going to another address, never told the server: FFmpeg went on converting it for 90 s, or for
  good when the page's last segment request started it again as it went, and on a one-processor NAS the next film
  waited for the processor (a skip took 9.4 s to show a picture). The player now says goodbye as the page goes,
  the stream ends 3 s later unless the page is reloaded, and the server starts nothing for a stream its viewer
  left. A film started at 1× and then played at 1.5× or more on a small server also kept its slower setting, as
  the stream counted as at its fastest already, so at 3× the player waited for every segment; it now goes on with
  the faster setting as soon as it falls behind (#956).
