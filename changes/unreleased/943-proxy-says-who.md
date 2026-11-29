Security
- **A proxy that doesn't say who the visitor is isn't taken for the visitor** (#943). A reverse proxy that sent
  headers of its own (`X-Real-IP`, `X-Forwarded-Proto`, `Via` and the like) but no `X-Forwarded-For` passed
  everyone on as itself: this computer, or a machine at home. Such a visitor is now an unknown one from the
  internet, from a listed proxy too, and a claim of HTTPS from a proxy that isn't listed counts only when that
  proxy is at home or on this machine. If your proxy is set up by hand, see that it sends `X-Forwarded-For` and
  is listed under trusted proxies in Settings, Remote Access; the common ones need nothing.
