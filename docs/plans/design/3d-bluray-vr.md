# 3D Blu-rays in stereo, on headsets and every screen

> **Status on 2026-12-09**
>
> **Planned.** Asked for by the owner on 2026-12-09. Nothing is built: no MVC decoder, no headset app. Today a 3D Blu-ray plays its 2D view ([Blu-ray](../../BLURAY.md#3d-4k-and-hdr)).

The owner plans native WittyMediaClient apps for Apple Vision Pro and Meta Quest. On them, a 3D Blu-ray should play in true stereo straight from the disc, with its menus, without anyone first converting it to an over-under (OU) or side-by-side (SBS) file.

The same disc should play on **every other client and in web browsers** too, with the output fitted to the screen: stereo where the screen can show it, 2D or another form where it can't (the owner, 2026-12-09).

**Nothing here has been built, tested or measured.** Guesses are marked **to verify**.

## The goal

- Insert a 3D Blu-ray image or folder on a headset and watch it in 3D, each eye seeing its own full picture.
- No conversion step, no second copy of the film on disk, no OU or SBS file kept anywhere.
- **This adds to the 3D the server already plays; it removes nothing.** Over-under and side-by-side videos, as files or on discs authored that way, keep playing as they do today, with the existing **3D video** and **Show 3D as** settings. MVC from the disc is one more kind of 3D source, not a replacement.
- The disc behaves as it does in 2D: first-play, menus, pop-up menu, chapters, sound, subtitles and angles.
- Every other client and browser plays the same disc, in whichever of the forms below fits its screen, chosen automatically and changeable by the viewer.
- AACS stays refused, as for every Blu-ray. Nothing here changes that rule.

## What's on a 3D disc

A Blu-ray 3D feature is H.264 **MVC** (Multiview Video Coding):

- the **base view**, an ordinary H.264 stream that any player shows as 2D, and
- the **dependent view**, coded with reference to the base view, which only an MVC decoder can use. It can sit in the same transport stream or in a separate one (the SS interleaved files), and the playlist's 3D extension data says which.

The playlist also says which eye the base view is. WittyBluray already reads this (`RightEyeBase` in `internal/bluray/types.go`), along with the MVC stream type (`0x20`), the 3D sub-path types (8 and 9) and the player registers for 3D output (PSR 21 to 24). Graphics (menus and subtitles) are drawn once and placed in depth by **offset sequences**: per-frame left and right shifts, carried in the dependent view's metadata or set by the menu itself.

## Decoding MVC

FFmpeg has no MVC decoder, which is why 3D discs play in 2D today. The choices, all **to verify**:

| Where it's decoded | For | Against |
|---|---|---|
| **On the server**, with an MVC-capable decoder (open-source MVC decoders exist outside FFmpeg; their licences must allow WittyBluray's AGPL) | One place for every headset; the headset gets ordinary video | Decoding plus re-encoding two full-HD eyes at once is heavy, and needs real hardware to measure |
| **On the headset**, sending it the base and dependent views as they are | No re-encode, best picture, least server work | Whether either platform's decoders accept MVC is unknown; a software decoder on the headset would have to be written or ported |
| **Hybrid**: the base view passed through untouched, the dependent view decoded on the server and re-encoded | Halves the server's encoding | Two streams to keep in step, and still needs an MVC decoder on the server |

The first step is to find a decoder whose licence fits, and measure its speed on the owner's hardware, before choosing.

## Getting both eyes to the headset

Whatever decodes MVC, the headset needs a left and a right picture for every frame.

| Way | For | Against |
|---|---|---|
| **Two streams**, one per eye, in step | Full resolution per eye; maps onto platforms that take a stereo pair | Two encodes, double the bandwidth, and both must stay frame-locked through seeks, pauses and network hiccups |
| **One frame-packed stream** (both eyes in one taller or wider frame, or the two views of one stereo-capable encode), built on the fly and never saved | One stream to seek and buffer; the existing transcoding path mostly carries it | A doubled frame at full resolution per eye is beyond some hardware decoders; packing at half resolution loses detail |
| **Pass-through MVC** (only if the headset decodes it) | No server work at all | Depends on the headset, see above |

A packed stream built on the fly is still not an OU or SBS **file**: nothing is written to the library, and the disc stays the only copy. The likely first version is one frame-packed stream at full resolution per eye where the headset's decoder allows it (**to verify** on each device), with two streams kept as the fallback.

The headset app tells the server what it can take (stereo layouts, decoders, resolutions) through the client capabilities it already reports, and the server picks.

## Every screen: 3D, 2D or something else

Once both views are decoded, the same disc can be shown many ways. Each client reports what its screen can do, the module offers the forms that fit, and the best one is picked by default. The viewer can change it in the viewing settings, remembered per disc as [3D settings per disc](3d-settings-per-disc.md) already does.

| Form | For | Built where (**to verify**) |
|---|---|---|
| **Stereo, each eye its own picture** | Headsets (the native apps, and WebXR in a headset's browser) | Packed frame or eye pair, as above |
| **Frame-packed, SBS or OU sent to the screen**, made on the fly | 3D TVs and projectors, through the desktop, Android TV or other apps where the platform can switch the screen to 3D | The module packs the frame; the app or the person switches the TV's 3D mode |
| **Red and cyan** (and other colour pairs) | Any screen, with paper glasses; the existing **Show 3D as** option | Built from both views on the server or in the player |
| **2D, one eye** | Any screen, and the default where nothing else fits | Just the base view, no MVC decoding needed: today's path |
| **Something else, later** | Ideas to weigh: depth-shifted 2D (wiggle), autostereo screens, glasses-free handhelds | Not designed |

- **Web browsers** get the same choices. A browser on a headset that offers WebXR can show true stereo; any other browser gets red and cyan, a packed frame for a 3D TV it's plugged into, or 2D. Whether WebXR video in each headset's browser is good enough is **to verify**.
- **Over-under and side-by-side videos stay supported.** The files and discs a library already holds keep their current playback and settings, and also gain these output forms: an SBS film can play in true stereo on a headset, or in red and cyan, the same as a disc. Whatever is built here must keep them working, and the tests for today's OU and SBS playback stay.
- Nothing is ever written to the library: every form is made as it plays.

## Menus and subtitles

- **HDMV menus and subtitle pictures** are drawn once and shifted per eye by the disc's offset sequences. The player already draws them over the video at their exact positions; in stereo it draws them twice, shifted left and right, so they sit at the depth the disc chose.
- The offsets must reach the app with the graphics, frame-accurate. Where they come from the dependent view's metadata, the MVC decoding step has to pull them out.
- **Pop-up menus** over a playing 3D film need the same treatment.
- **BD-J menus** can draw in stereo too. First version: show them flat (the same picture in both eyes) and say so; real stereo BD-J later.
- With no offsets, graphics sit at screen depth, which is what most players do.

## What belongs in WittyBluray, not the server

Per [MODULARITY.md](../../../MODULARITY.md), the server holds nothing only one module uses.

**In WittyBluray (module repository):**

- reading the 3D playlist, the SS files and the eye order (moving out of the server's `internal/bluray` with the rest of the module);
- MVC decoding or pass-through, and building the stereo stream or pair;
- offset sequences for menus and subtitles;
- turning 3D on in the player registers when the client can show it;
- its settings (3D on or off per disc, as [3D settings per disc](3d-settings-per-disc.md) already keeps it per disc).

**General host pieces the server offers any module** (not Blu-ray-specific):

- a **stereo video** description in playback: a stream can be mono, a packed stereo frame (with its layout), or a pair of eye streams;
- client **capabilities** for stereo display and layouts (headset, 3D TV mode, WebXR, none), passed to the module that plays;
- a **3D output** choice in the viewing settings that every app and the web app draw the same way;
- a way to send more than one synced stream for one playback, if two streams are chosen.

Other modules (a 3D file in a video library, WittyDVD never) can then use the same stereo path.

## What belongs in the headset apps

New WittyMediaClient apps for Apple Vision Pro and Meta Quest, in the WittyMediaClient family and repository:

- a stereo video player that takes a packed frame or an eye pair and shows each eye its own picture;
- drawing menus and subtitles per eye at the offsets the module sends;
- remote, controller and hand input mapped to the same remote keys (arrows, OK, Menu, Top menu, colour keys);
- a screen in a room, its size and distance set by the person;
- reporting stereo capabilities to the server;
- the rest of the client, drawn from the server's pages like every other app, and looking the same as on every other platform.

The other apps and the web app need less: report what the screen can do, play the form the module sends, and draw the 3D output choice. Neither headset app exists yet. Both need their platform's SDK, a developer account and real headsets.

## Open questions

1. **Decoder:** which MVC decoder, with which licence, and how fast on the owner's hardware?
2. **Where to decode:** the server, the headset, or both? Can either headset decode MVC in hardware?
3. **Stream shape:** one packed stream or two, per headset; and at what resolution and bitrate per eye over Wi-Fi?
4. **Sync:** how a pair of eye streams stays frame-locked through seeks and buffering, if that's chosen.
5. **Graphics depth:** do offset sequences come through cleanly from the decoder, and do pop-up menus over 3D work?
6. **BD-J in stereo:** worth doing, or flat for good?
7. **Other screens:** which platforms can switch a TV into 3D on their own, which forms come first after stereo and 2D, and is WebXR in a headset's browser good enough to count as a headset client?
8. **Order:** after WittyBluray moves out of the server, or with that move?
9. **Keeping OU and SBS working:** which existing tests cover them today, and which new ones are needed so the shared 3D path can't break them.
10. **Testing:** a 3D disc the owner can use for tests, and real headsets. Never name test discs in public.

---

<sub>Future plans, written 2026-12-09. Not built, not tested.</sub>
