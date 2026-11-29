// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package logging

import (
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"regexp"
	"strings"
	"sync"
)

// Explanation is a failure in plain words, with what to do about it.
type Explanation struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	What  string `json:"what"`
	Fix   string `json:"fix"`
}

type explainRule struct {
	match *regexp.Regexp
	Explanation
}

// The failures people run into most. First match wins, so the specific ones come
// first. Keep them short: this is what someone reads when something is broken.
var explainRules = sync.OnceValue(func() []explainRule {
	return []explainRule{
		{regexp.MustCompile(`(?i)permission[= ]"?screen-recording|record the screen|screen ?capture.*(denied|permission|not permitted)|CGPreflightScreenCaptureAccess`), Explanation{"mac-screen-recording", "macOS hasn't let the server record the screen",
			i18n.T("Emulators run on this Mac need Screen Recording permission to show their picture, and macOS hasn't given it."),
			i18n.T("Open System Settings, Privacy & Security, Screen & System Audio Recording, turn it on for the program that runs the server, then start the server again.")}},
		{regexp.MustCompile(`(?i)permission[= ]"?accessibility|send key presses|CGPreflightPostEventAccess|accessibility permission`), Explanation{"mac-accessibility", "macOS hasn't let the server send input",
			i18n.T("Emulators run on this Mac need Accessibility permission to receive key presses and controller input, and macOS hasn't given it."),
			i18n.T("Open System Settings, Privacy & Security, Accessibility, turn it on for the program that runs the server, then start the server again.")}},
		{regexp.MustCompile(`(?i)no stem separator|stem separator.*(missing|not found)`), Explanation{"separator-missing", i18n.T("No vocal separator is installed"),
			i18n.T("Karaoke needs Demucs, Spleeter or audio-separator to separate a song's vocals, and none was found."),
			i18n.T("Install Demucs (pip install demucs) or Spleeter for the account that runs the server. Until then songs get an approximate instrumental.")}},
		{regexp.MustCompile(`(?i)peer-to-peer test step.*state=fail|no relay holds a place|peer-to-peer.*(couldn't|could not) (start|reach)`), Explanation{"p2p-unreachable", "Devices away from home can't reach this server over a private connection",
			i18n.T("Computers outside your network couldn't connect directly, and no relay is carrying the connection."),
			i18n.T("Turn on Relays in Settings, Remote Access, Private connections, or let your router map a port (UPnP or NAT-PMP). Repair's Features checks say which layer is stuck.")}},
		{regexp.MustCompile(`(?i)with an override|under (a manual )?override|override (set|installed)`), Explanation{"module-override", i18n.T("A module is running under a manual override"),
			i18n.T("An administrator chose to skip a check this module would normally have to pass, such as its signature or the server version it needs."),
			i18n.T("That's allowed, and recorded with who did it. Remove the override in Settings, Module store when a version that passes the checks is out.")}},
		{regexp.MustCompile(`(?i)every backup (of a channel )?failed|channels? failed (its|their) health check`), Explanation{"channel-failing", i18n.T("A channel source isn't answering"),
			i18n.T("The playlist or tuner didn't give a working stream for these channels."),
			i18n.T("Check the source's address and login in Live TV, Sources, or whether the subscription has ended.")}},
		{regexp.MustCompile(`(?i)CSS[- ]scrambled|\bAACS\b|\bBD\+|encrypted|copy protect`), Explanation{"encrypted", i18n.T("This disc is copy-protected"),
			i18n.T("The image or folder is still encrypted. WittyMediaServer never decrypts anything, so it can't play it."),
			i18n.T("Encrypted media isn't supported, and nothing here can change that. A disc or file without copy protection will play.")}},
		{regexp.MustCompile(`(?i)no space left|not enough space|disk full|ENOSPC|quota exceeded`), Explanation{"disk-full", i18n.T("A disk is full"),
			i18n.T("Something couldn't be written because the disk has no room left."),
			i18n.T("Free some space, or move the transcode folder to a bigger disk. Settings, WittyDiagnoser shows every folder's free space.")}},
		{regexp.MustCompile(`(?i)moov atom not found|invalid data found|could not find codec parameters|end of file.*header|truncat|corrupt|EBML header parsing failed|file format not recognized`), Explanation{"damaged-file", i18n.T("This file looks damaged"),
			i18n.T("FFmpeg couldn't make sense of the file. It may be incomplete, damaged, or not really a video."),
			i18n.T("Try the file in another program. If it fails there too, replace it. WittyDiagnoser can check the drive it is on.")}},
		{regexp.MustCompile(`(?i)(cannot load|failed to load|error loading).*(nvcuvid|nvenc|amf|libmfx|qsv|vaapi)|no nvenc capable|no capable devices|device creation failed|driver does not support|nvenc.*(error|failed)|hw(?:accel| encoder).*failed|h264_(?:nvenc|qsv|amf|vaapi)`), Explanation{"hw-encoder", i18n.T("The graphics card's encoder failed"),
			i18n.T("Hardware transcoding was asked for, but the graphics card or its driver wouldn't do it."),
			i18n.T("Update the graphics driver, or turn off this encoder in Settings, Transcoding. Software transcoding still works.")}},
		{regexp.MustCompile(`(?i)unknown encoder|encoder .* not found|decoder .* not found|no decoder|unsupported codec`), Explanation{"missing-codec", i18n.T("FFmpeg can't handle this format"),
			i18n.T("This build of FFmpeg doesn't include what the file needs."),
			"Use a fuller FFmpeg: Settings, About shows which one is in use and WMS_FFMPEG picks another."}},
		{regexp.MustCompile(`(?i)ffmpeg not found|ffprobe not found|executable file not found|the program was not found`), Explanation{"missing-program", i18n.T("A program it needs wasn't found"),
			"FFmpeg, or another program the server runs, isn't where it was expected.",
			"Keep bin/ffmpeg next to the server, install it on the PATH, or set WMS_FFMPEG."}},
		{regexp.MustCompile(`(?i)database is locked|sqlite_busy`), Explanation{"db-busy", i18n.T("The database was busy"),
			i18n.T("Too much was writing to the database at once, or another program has it open."),
			i18n.T("Usually this passes. If it keeps happening, make sure the data folder is on a local disk, not a network drive, and no backup tool is holding it.")}},
		{regexp.MustCompile(`(?i)database disk image is malformed|disk i/o error|sqlite_corrupt|sqlite_ioerr`), Explanation{"db-damaged", i18n.T("The database has a problem"),
			i18n.T("The disk holding the database failed a read or write, or the database file is damaged."),
			i18n.T("Stop the server and copy the data folder somewhere safe, then run WittyDiagnoser on the data folder.")}},
		{regexp.MustCompile(`(?i)out of memory|cannot allocate memory|memory limit|ran out of memory`), Explanation{"memory", i18n.T("It ran out of memory"),
			i18n.T("The computer didn't have enough free memory for this."),
			i18n.T("Close other programs, or lower how many transcodes run at once in Settings, Transcoding.")}},
		{regexp.MustCompile(`(?i)too many open files|EMFILE`), Explanation{"file-limit", i18n.T("Too many files open"),
			i18n.T("The system's limit on open files was reached."),
			i18n.T("Raise the limit (ulimit -n, or LimitNOFILE in the service file) and restart the server.")}},
		{regexp.MustCompile(`(?i)address already in use|only one usage of each socket address|bind: `), Explanation{"port-busy", i18n.T("The port is taken"),
			i18n.T("Another program, or another copy of the server, is already using this port."),
			i18n.T("Stop the other program, or start this one on another port with -listen.")}},
		{regexp.MustCompile(`(?i)signature|files have changed since they were installed|not signed|verification failed|checksum`), Explanation{"verify-failed", i18n.T("A download or module didn't pass its check"),
			i18n.T("What was downloaded or installed doesn't match its signature, so it wasn't used."),
			i18n.T("Try again. If it keeps failing, check the connection, and reinstall the module from Settings, Module store.")}},
		{regexp.MustCompile(`(?i)(core|cores?\b).*(load|missing|not found|failed|no such)|the runner failed|game runner|wittyplay-game-runner|wittyplay-host|runner .*(crash|exit|invalid)|libretro|retro_load`), Explanation{"game-runner", i18n.T("The game couldn't run"),
			i18n.T("The emulator core is missing or stopped, or it doesn't like this game file."),
			i18n.T("Check the core is installed in Settings, Consoles & cores, and that the game file works in another emulator. The lines above show what the core said.")}},
		{regexp.MustCompile(`(?i)tuner|no signal|tune failed|no tuner|channel lock`), Explanation{"tuner", i18n.T("The tuner had a problem"),
			i18n.T("A tuner didn't answer, is in use, or found no signal on this channel."),
			i18n.T("Check the tuner is on and reachable, and that another program isn't using it. Settings, Live TV can scan again.")}},
		{regexp.MustCompile(`(?i)acme|certificate|x509|tls handshake|lets ?encrypt`), Explanation{"tls", i18n.T("An HTTPS certificate problem"),
			i18n.T("A secure connection couldn't be made, or the certificate couldn't be renewed."),
			i18n.T("Check the server's address and that the port is reachable from outside: Settings, Remote Access can test it.")}},
		{regexp.MustCompile(`(?i)upnp|nat-?pmp|pcp|port ?map|router`), Explanation{"router", i18n.T("Your router didn't open the port"),
			i18n.T("Automatic port mapping failed, so the server may not be reachable from outside."),
			i18n.T("Turn on UPnP on the router or forward the port by hand. Settings, Remote Access has a check.")}},
		{regexp.MustCompile(`(?i)account locked|too many (?:failed|attempts|sign)|locked out`), Explanation{"lockout", i18n.T("Too many failed sign-ins"),
			i18n.T("Someone kept typing the wrong password, so sign-in waits for a while."),
			i18n.T("Wait a few minutes. If it wasn't you, check who can reach this server.")}},
		{regexp.MustCompile(`(?i)permission denied|access is denied|operation not permitted|EACCES|EPERM`), Explanation{"permission", i18n.T("The server wasn't allowed"),
			i18n.T("The account running the server doesn't have the rights for this file or folder."),
			i18n.T("Give that account access to the folder. On a NAS or Docker, check the mount's user. WittyDiagnoser checks this for every library.")}},
		{regexp.MustCompile(`(?i)no such file|cannot find the (?:file|path)|file not found|not found on disk|ENOENT|path not found`), Explanation{"missing-file", i18n.T("A file is missing"),
			i18n.T("The file or folder isn't there any more. A disk may be unplugged, or the file moved."),
			i18n.T("Check the drive is connected, then scan the library again.")}},
		{regexp.MustCompile(`(?i)input/output error|i/o error|EIO|data error|cyclic redundancy|bad sector|unreadable`), Explanation{"io-error", i18n.T("The disk couldn't read this"),
			i18n.T("The drive reported an error reading the data. This can mean it is failing."),
			i18n.T("Back up what is on that drive soon, and run WittyDiagnoser's storage check on it.")}},
		{regexp.MustCompile(`(?i)MEDIA_ERR|media error|hls.*(fatal|error)|manifest(?:load|parsing)|bufferstall|player error|decode error`), Explanation{"player", i18n.T("The player gave up"),
			i18n.T("The app couldn't load or decode the stream."),
			i18n.T("Try again, or try lowering the quality. The lines with the same session show what the server was doing at that moment.")}},
		{regexp.MustCompile(`(?i)connection refused|no such host|i/o timeout|network is unreachable|connection reset|timeout|deadline exceeded|tls: |EOF$`), Explanation{"network", i18n.T("A connection failed"),
			i18n.T("Something on the network didn't answer: a website, a tuner or another device."),
			i18n.T("Check that device and the internet connection. This often passes by itself.")}},
		{regexp.MustCompile(`(?i)a part of the server crashed|panic`), Explanation{"crash", i18n.T("Part of the server crashed"),
			i18n.T("A bug stopped one task. The server caught it and carried on."),
			i18n.T("Send the support bundle with your bug report. It is in Settings, WittyLog.")}},
	}
})

// Explain finds a plain-language explanation for a record, if there is one. It
// looks at the message, and at what an error or a process said.
func Explain(rec *Record) *Explanation {
	var b strings.Builder
	b.WriteString(rec.Msg)
	for i := range rec.Attrs {
		switch rec.Attrs[i].K {
		case "err", "error", "stderr", "reason", "panic", "output", "kind":
			b.WriteByte('\n')
			v := rec.Attrs[i].V
			if len(v) > 8<<10 {
				v = v[len(v)-8<<10:]
			}
			b.WriteString(v)
		case "permission", "state": // which macOS permission is missing; how a test step went
			b.WriteString(" " + rec.Attrs[i].K + "=" + rec.Attrs[i].V)
		}
	}
	text := b.String()
	rules := explainRules()
	for i := range rules {
		if rules[i].match.MatchString(text) {
			e := rules[i].Explanation
			return &e
		}
	}
	return nil
}
