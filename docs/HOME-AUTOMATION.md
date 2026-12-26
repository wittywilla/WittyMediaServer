# Home automation

Lights down when the film starts, up when it stops. WittyMediaServer can call a hub in your house, such as a home
automation box, each time a device starts, pauses, goes on with or stops playing. Your hub decides what happens then.

It is off until an administrator sets it up, under **Settings → Server settings → Home automation**.

## Setting it up

1. In your hub, make an address that can be called (many call this a webhook) and let it take a POST with JSON.
2. Type that address under **Its address**. It has to be another device on your home network, such as
   `http://192.168.1.20:8123/api/webhook/lights`.
3. Think of a **signing secret** of 16 characters or more, and give your hub the same one.
4. Turn on **Call your hub**, save, and press **Send a test**.

Films, shows, videos and channels count. Turn on **Music and audiobooks too** if your hub should hear of those as well.

## What your hub is sent

```json
{
  "event": "started",
  "media": "video",
  "device": { "id": "12", "name": "Living room TV" },
  "id": "5f0c6f1d8a1e4f0b9d6f3b7a2c4e8d10",
  "at": 1795000000
}
```

- `event` is `started`, `paused`, `resumed`, `stopped`, or `test` for a test, which has no device.
- `media` is `video` or `audio`.
- `device.name` is the name the device signed in with, so that only the lights beside it change.
- `at` is the time in seconds since 1970, and `id` is new for each call.

What is played and who plays it aren't sent.

The header `X-WittyMediaServer-Signature` is `sha256=` and the hex of the body's HMAC-SHA256 under your secret. Have
your hub check it, and refuse a call that is more than a minute old or whose `id` it has had before.

Your hub has five seconds to answer with success. A call that fails isn't made again. Skipping about in a film, or going
on to the next episode, makes no calls.

## What it can't call

Only another device in the house is ever called: an address of the kind home networks use (`192.168.…`, `10.…`,
`172.16.…` to `172.31.…`, or `fd…`). This server itself, an address on the internet and one of a private network such as
a VPN's are refused, also when a name leads there. A hub on the same computer as the server can't be called for that
reason.

A test that fails doesn't say why. That way the page can't be used to find out what else is on your network.

A backup without a password leaves the address and the secret out.

---

<sub>WittyMediaServer documentation</sub>
