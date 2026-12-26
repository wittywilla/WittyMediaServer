# Coming from the Go versions

When the data folder holds the old `wms.db` and the server has no account yet, first-time setup offers to bring it over.
It asks for the setup code before it says anything about what is there. The old files are only read.

**Comes over:** the server's name and colors, region, language, metadata and sharing choices, and port; people with their
roles and limits; libraries and their folders; titles' details, your own changes, chosen artwork and collections; what was
watched, positions, ratings, favorites and lists.

**Doesn't:** passwords (the administrator chooses a new one, and sets everyone else's in Settings), two-step sign-in, API
and service keys, modules' data, channels, recordings, statistics, play history, paired devices, share links, themes and
caches.

A title is found again by its file's place in its library's folder, else by catalog number, else by title and year. All of
it comes over or nothing does.

---

<sub>WittyMediaServer documentation</sub>
