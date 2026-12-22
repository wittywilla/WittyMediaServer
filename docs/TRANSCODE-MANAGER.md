# Using the transcode manager

Use this guide to connect a transcode manager server you already run, so this server can show what it's doing and hand it files. You don't need the transcode manager to convert your library: the built-in engine does that, and [Library transcoding](LIBRARY-TRANSCODING.md) explains it.

**This connection has never been run against a real transcode manager.** It was written from the transcode manager's published API and tested against a stand-in. Downloading it binds whoever does it to its licence, so it hasn't been done here. If something doesn't work, the page says what the transcode manager answered.

## What the transcode manager is, and why it isn't included

The transcode manager is a separate program, made by other people, that converts video across several computers. Its server and node aren't open source. They come under their own licence, with free and paid tiers, which forbids redistributing or reverse engineering them.

So this server doesn't include the transcode manager, doesn't download it and doesn't install it. You install it from its own website and agree to its terms yourself. No code or plugin from it is used here.

The converter built into this server is its own, written on FFmpeg, and is complete without the transcode manager.

## Connecting it


![The Library transcoding page in Settings, where the transcode manager is connected](images/settings-library-transcoding.webp)
*Settings, Library transcoding.*
1. Install the transcode manager on any machine.
2. In the transcode manager, make an API key under **Tools, API Keys**. If its sign-in is off, you can leave the key out.
3. Here, go to **Settings → Library transcoding → Connect your own transcode manager**.
4. Enter its address with its server port, which is 8266 unless you changed it. It isn't the web page's port:

   ```
   http://192.168.1.20:8266
   ```

5. Enter the API key, and press **Test the connection**. You'll see its version, its nodes, what they're working on, and how many libraries it has.
6. Turn on **Use this connection**, and press **Save the connection**.

With the switch off, nothing contacts the transcode manager. A saved key is only ever sent to the address it was saved for, and if you change the address you're asked for the key again. **Forget the saved key** removes it.

## Handing it a library

1. With the connection on, test it, so that the transcode manager's libraries are listed.
2. Under **Handing files to the transcode manager**, choose a **The transcode manager library** for your library.
3. If the two machines call the folder by different names, fill in **Folder name here** and **Folder name in the transcode manager**, such as `/srv/films` and `/media`.
4. Press **Save the connection**.
5. Press **Ask the transcode manager to look through this library**.

The transcode manager then looks for files it hasn't seen. Its own plugins and flows decide what happens to each one.

## Nodes

A transcode manager node connects to a transcode manager server. How they talk isn't documented for anything else to use, so stock nodes can't connect to this server, and working it out from the programs would break its licence.

Attach your nodes to your the transcode manager server as usual, and connect that server here. You'll see the nodes on this page, and what they're doing in the activity panel. This server has no worker nodes of its own.

## What it shows in the activity panel

While the transcode manager's nodes have files to work on, an entry appears in the activity panel, for administrators:

- **The transcode manager is working**, with how many files on how many nodes, such as "3 files on 2 nodes".
- The average progress of those files, and the name of one of them.
- When they finish, "The transcode manager finished what it was doing".
- If it stops answering partway through, "The transcode manager stopped answering, so there's no telling what it's doing now". It waits for three missed answers first, so a quick restart of the transcode manager doesn't set this off.

The transcode manager can't announce anything, so this server asks it: every 20 seconds while something's going on or someone has the panel open, and every 2 minutes otherwise. You can look at what it's doing, but you can't pause or cancel it from here.

## What the transcode manager does to your files

The transcode manager's rules apply, not this server's. None of the checks in [What it does to your files](LIBRARY-TRANSCODING.md#what-it-does-to-your-files) happen, so a recipe chosen on the Library transcoding page has no effect on what the transcode manager does, and there's no **Put the original back** for its work. The transcode manager's own terms say it isn't responsible for data lost during processing, so test it on a few files first.

**If it replaces a file under the same name,** the next scan picks up the new details, and the item stays the same.

**If it changes the file's extension,** this server sees a new file on its next scan, and what's been watched doesn't carry over to it. To avoid that, have the transcode manager keep the extension, such as MKV to MKV, or use the [built-in converter](LIBRARY-TRANSCODING.md), which keeps an item's history when the extension changes.

## If it won't connect

| What it says | What to do |
|---|---|
| Nothing answered at that address | Check that the transcode manager is running, and that the address and server port are right |
| It doesn't look like a transcode manager server | You may have the web page's port. Use the server port |
| The transcode manager refused the API key | Make a new one in the transcode manager under **Tools, API Keys** |
| The transcode manager said no to that request | The transcode manager understood and refused. Look in the transcode manager's own log |
| None of those files could be named in the transcode manager's terms | Check **Folder name here** and **Folder name in the transcode manager** for this library |

## For developers

To check the connection against a real transcode manager you've installed yourself:

```bash
WMS_TRANSCODE_MANAGER_URL=http://192.168.1.20:8266 WMS_TRANSCODE_MANAGER_KEY=your-key go test ./internal/libtranscode/manager -run TestLive -v
```

---

<sub>WittyMediaServer documentation</sub>
