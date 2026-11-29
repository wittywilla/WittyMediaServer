Fixed
- **A film you left stays stopped.** When a viewer left a converted film, the page's last segment request, still
  waiting as the page went, started FFmpeg again in a stream the server had already ended, and nothing could stop
  it: on a one-processor NAS the next film shared the processor with one nobody watched (a skip took 9.4 s to show
  a picture). An ended stream now starts nothing (#956).
