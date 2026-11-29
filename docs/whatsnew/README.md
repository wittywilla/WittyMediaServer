# What's new cards

Post-update setup's What's new step ([POST-UPDATE-SETUP.md](../POST-UPDATE-SETUP.md)) shows cards from these files.
There is one file per minor release, named after it (`0.9.json`), shipped inside the server (`whatsnew.go` embeds
them). A release with no file shows no What's new step.

```json
{
  "version": "0.9",
  "cards": [
    { "id": "modules-09", "title": "Modules made for this version", "body": "One or two sentences.",
      "link": "/settings/modules", "linkLabel": "Show me", "image": "/whatsnew/modules.png" }
  ]
}
```

- Two to six cards a release. `title` and `body` are plain words; `id` is unique within the file.
- `link` (optional) is a page of the web app, starting with `/`. Nothing outside the app is linked.
- `image` (optional) is a picture under the web app's own files (`web/public`), never an outside address.
- An update that skips minors (0.9 → 0.11) shows every minor's cards in between, newest first, at most 10.
