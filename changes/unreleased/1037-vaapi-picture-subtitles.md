Fixed
- **Picture subtitles with VA-API stay on the graphics chip.** A film whose DVD, Blu-ray or DVB subtitles were
  drawn into the picture failed its first try on VA-API (Intel and AMD on Linux), because the picture went to
  the chip before the subtitle was laid over it, and the film then went on converting on the processor. The
  subtitle is now laid over first (#1037).
