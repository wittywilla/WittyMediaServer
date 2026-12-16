// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package main

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"os"
	"runtime"
	"slices"
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/config"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

// cmdHardware says which graphics devices the server can see and which hardware
// encoders work, the same test Settings shows, without a server running. In a
// container: docker exec wittymediaserver wittymediaserver hardware
//
//	wittymediaserver hardware [-config file] [-ffmpeg path] [--json] [--test]
//
// --test also plays a film and a channel through the server's own stream code with each encoder
// that works and with the processor, and times them (hardware_check.go).
func cmdHardware(args []string) int {
	asJSON := slices.Contains(args, "--json") || slices.Contains(args, "-json")
	check := slices.Contains(args, "--test") || slices.Contains(args, "-test")
	args = slices.DeleteFunc(slices.Clone(args), func(a string) bool { return a == "--json" || a == "-json" || a == "--test" || a == "-test" })
	slog.SetDefault(slog.New(slog.NewTextHandler(io.Discard, nil)))
	cfg, err := config.ParseOnly(args)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 2
	}
	tools, err := ffmpeg.Locate(cfg.FFmpegPath, cfg.FFprobePath)
	if err != nil {
		fmt.Fprintln(os.Stderr, "FFmpeg:", err)
		return 2
	}
	tools.ProbeHardware(context.Background())
	list, _ := tools.HardwareStatus()
	gpus := ffmpeg.GPUs()
	va, _ := ffmpeg.VAInfoFound()
	working := slices.ContainsFunc(list, func(h ffmpeg.HWStatus) bool { return h.Working })
	if asJSON {
		out, _ := json.MarshalIndent(map[string]any{"container": ffmpeg.InContainer(), "user": os.Getuid(), "groups": ffmpeg.OwnGroups(), "gpus": gpus, "encoders": list, "graphics": tools.GraphicsStatus(), "vainfo": va}, "", "  ")
		fmt.Println(string(out))
	} else {
		fmt.Printf("FFmpeg: %s\nRunning as user %d, groups %v", tools.FFmpeg, os.Getuid(), ffmpeg.OwnGroups())
		if ffmpeg.InContainer() {
			fmt.Print(", in a container")
		}
		fmt.Println()
		fmt.Println("\nGraphics devices:")
		switch {
		case len(gpus) == 0 && runtime.GOOS != "linux" && runtime.GOOS != "freebsd":
			// Windows and macOS have no device files to list: the encoders' own tests below find the chip.
			fmt.Println("  not listed on this system: the hardware encoders below are tested instead")
		case len(gpus) == 0:
			fmt.Println("  none found")
		}
		for _, d := range gpus {
			fmt.Printf("  %s  vendor %s, driver %s, group %d, mode %s\n", d.Path, orDash(d.Vendor), orDash(d.Driver), d.Group, orDash(d.Mode))
			if d.Usable {
				fmt.Println("    can be used")
			} else {
				fmt.Println("    can't be used:", d.Problem)
				if d.Fix != "" {
					fmt.Println("    fix:", d.Fix)
				}
			}
		}
		if va.Device != "" {
			fmt.Printf("\nVA-API driver on %s (vainfo):\n", va.Device)
			switch {
			case len(va.Decode) > 0:
				fmt.Printf("  %s\n  decodes: %s\n  encodes: %s\n", orDash(va.Driver), strings.Join(slices.Sorted(maps.Keys(va.Decode)), " "), strings.Join(slices.Sorted(maps.Keys(va.Encode)), " "))
				if va.LowPowerOnly {
					fmt.Println("  H.264 is encoded in low-power mode only: a bitrate limit needs the HuC firmware (i915.enable_guc=2 on the host)")
				}
			case va.Error != "":
				fmt.Println("  vainfo failed:", va.Error)
			default:
				fmt.Println("  vainfo isn't installed")
			}
			if d := os.Getenv("LIBVA_DRIVER_NAME"); d != "" {
				fmt.Println("  LIBVA_DRIVER_NAME is set to", d, "(unset it to let VA-API choose iHD or i965 by itself)")
			}
		}
		fmt.Println("\nHardware encoders:")
		for _, h := range list {
			state := "works"
			switch {
			case !h.Compiled:
				state = "not in this FFmpeg"
			case !h.Working && h.Reason != "":
				state = "not used: " + h.Reason
			case !h.Working && h.Tested:
				state = "failed: " + h.Error
			case !h.Working:
				state = "not for this system"
			}
			dev := ""
			if h.Device != "" {
				dev = " (" + h.Device + ")"
			}
			fmt.Printf("  %-18s %s%s\n", h.Name, state, dev)
			if h.NoCap {
				fmt.Printf("  %-18s with a bitrate limit: not used. %s\n", "", h.CapReason)
			}
		}
		g := tools.GraphicsStatus()
		fmt.Println("\nWhat the graphics chip is used for:")
		for _, c := range []struct {
			name string
			c    ffmpeg.GraphicsCheck
		}{{"Video encoding", g.VAAPI}, {"Games, OpenGL (EGL)", g.EGL}, {"Games, Vulkan", g.Vulkan}} {
			if c.c.OK {
				fmt.Printf("  %-20s yes: %s\n", c.name, c.c.Detail)
			} else {
				fmt.Printf("  %-20s no: %s\n", c.name, c.c.Detail)
			}
		}
	}
	if check && !asJSON {
		hardwareCheck(os.Stdout, cfg, tools, list)
	}
	if !working {
		return 1
	}
	return 0
}

func orDash(s string) string {
	if s == "" {
		return "-"
	}
	return s
}
