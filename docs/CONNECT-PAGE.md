# The Connect page

The website's page for reaching your own server from a browser: open the server's `.wittyrelay` file, and the web app
runs over an encrypted connection from the browser to the server. Nothing of the file is uploaded anywhere.

Source: `web/src/connect`, `web/connect`, `web/public-connect` (its service worker and headers).

## Build

    cd web && npm run build:connect

`web/dist-connect` holds plain static files. The browser's half of the connection is built from the WittyRelay commit
in `web/relay-sdk.json`.

## Hosting

- https only.
- The host must send the headers in `_headers`, for `sw.js` too. A host that can't send headers is not suitable.
- Every address that is no file answers with `index.html`.

## Not offered from a browser

- Module pages that run their own scripts, and downloads.
- Password fields on screens a server describes.
- Notices while the page is closed.
- A typed code or a link instead of the file.
- Networks that let no UDP out.

---

<sub>WittyMediaServer documentation</sub>
