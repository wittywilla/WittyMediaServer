// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The graphics devices the server can see and whether it may use them (LIB2-070's first half).
//!
//! Hardware encoders fail in ways FFmpeg doesn't explain ("No VA display found"), so the server looks at the device itself:
//! a container that can't open the render node is the usual reason, and the fix is one line of the compose file. The
//! reading of `/dev` and `/sys` is for Linux and FreeBSD only; everything that explains a result is pure and tested on
//! fixture text and folders.

#[cfg(unix)]
use std::path::Path;

/// A graphics device the server can see, and whether it may use it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GpuDevice {
    /// `/dev/dri/renderD128`, `/dev/nvidia0`, `/dev/dxg`.
    pub path: String,
    /// `intel`, `amd`, `nvidia` or `other`, when the system says.
    pub vendor: String,
    /// The kernel's driver: i915, xe, amdgpu, nvidia.
    pub driver: String,
    /// The group ID that owns it; -1 when unknown.
    pub group: i64,
    /// Its permissions, such as `0660`.
    pub mode: String,
    /// The server opened it.
    pub usable: bool,
    /// Why it can't be used, in plain words.
    pub problem: String,
    /// What to do about it.
    pub fix: String,
}

impl GpuDevice {
    /// A device at a path that nothing is known about yet.
    pub fn at(path: &str) -> GpuDevice {
        GpuDevice { path: path.to_string(), group: -1, ..GpuDevice::default() }
    }
}

/// The render nodes the hardware encoders are given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Devices {
    /// The render node for VA-API.
    pub vaapi: String,
    /// The Intel render node Quick Sync is given; empty to let FFmpeg choose.
    pub qsv: String,
    /// The devices are files in `/dev` (Linux, FreeBSD): Quick Sync works through VA-API there and is told which node.
    pub unix_gpu: bool,
}

/// Used until the devices have been looked at.
pub const DEFAULT_VAAPI_DEVICE: &str = "/dev/dri/renderD128";

impl Default for Devices {
    fn default() -> Self {
        Devices {
            vaapi: DEFAULT_VAAPI_DEVICE.into(),
            qsv: String::new(),
            unix_gpu: cfg!(any(target_os = "linux", target_os = "freebsd")),
        }
    }
}

impl Devices {
    /// The devices for what was found: VA-API takes the best render node (Intel's or AMD's first), Quick Sync Intel's.
    pub fn from_found(gpus: &[GpuDevice]) -> Devices {
        let mut d = Devices::default();
        if let Some(g) = pick_render(gpus, "") {
            d.vaapi = g.path.clone();
        }
        if let Some(g) = pick_render(gpus, "intel") {
            d.qsv = g.path.clone();
        }
        d
    }

    /// The input options that give a hardware encoder family (`vaapi`, `qsv`) the device found for it; none for one that
    /// needs none. On Linux Quick Sync works through VA-API, on the first render node unless told: wrong when an AMD or
    /// NVIDIA card's node comes before Intel's. When Intel's is the first, FFmpeg's own choice is left alone.
    pub fn device_args(&self, family: &str) -> Vec<String> {
        match family {
            "vaapi" => {
                let dev = if self.vaapi.is_empty() { DEFAULT_VAAPI_DEVICE } else { &self.vaapi };
                vec!["-vaapi_device".into(), dev.to_string()]
            }
            "qsv" if !self.qsv.is_empty() && self.qsv != DEFAULT_VAAPI_DEVICE && self.unix_gpu => {
                vec!["-init_hw_device".into(), format!("qsv=qs:hw,child_device={}", self.qsv)]
            }
            _ => Vec::new(),
        }
    }
}

/// The device a list of input options names, if any.
pub fn device_of(input_args: &[String]) -> Option<String> {
    for (i, a) in input_args.iter().enumerate() {
        if a == "-vaapi_device" && i + 1 < input_args.len() {
            return Some(input_args[i + 1].clone());
        }
        if let Some((_, dev)) = a.split_once("child_device=") {
            return Some(dev.to_string());
        }
    }
    None
}

/// Names a PCI vendor ID as `/sys` writes it.
pub fn vendor_of(id: &str) -> &'static str {
    match id.trim().to_ascii_lowercase().as_str() {
        "" => "",
        "0x8086" => "intel",
        "0x1002" | "0x1022" => "amd",
        "0x10de" => "nvidia",
        _ => "other",
    }
}

/// Guesses the vendor from the kernel driver when `/sys` has no vendor file.
pub fn vendor_of_driver(driver: &str) -> &'static str {
    match driver {
        "i915" | "xe" => "intel",
        "amdgpu" | "radeon" => "amd",
        "nvidia" | "nouveau" => "nvidia",
        "" => "",
        _ => "other",
    }
}

/// Whether the server runs in a container (the image sets `WITTY_DOCKER=1`; Docker and Podman leave a file at the root too).
pub fn in_container() -> bool {
    std::env::var("WITTY_DOCKER").is_ok_and(|v| v == "1")
        || ["/.dockerenv", "/run/.containerenv"].iter().any(|f| std::path::Path::new(f).exists())
}

/// The process's group IDs, its main one first.
#[cfg(unix)]
pub fn own_groups() -> Vec<u32> {
    let mut gs = vec![rustix::process::getgid().as_raw()];
    for g in rustix::process::getgroups().unwrap_or_default() {
        if !gs.contains(&g.as_raw()) {
            gs.push(g.as_raw());
        }
    }
    gs
}

/// The process's user ID.
#[cfg(unix)]
pub fn own_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// A group's name from the text of `/etc/group`, or its number when the file doesn't know it (a container's rarely has the
/// host's render group).
pub fn group_name_in(etc_group: &str, gid: i64) -> String {
    for line in etc_group.lines() {
        let mut f = line.split(':');
        if let (Some(name), Some(_), Some(id)) = (f.next(), f.next(), f.next())
            && id.trim().parse::<i64>().is_ok_and(|n| n == gid)
            && !name.is_empty()
        {
            return name.to_string();
        }
    }
    gid.to_string()
}

fn group_name(gid: i64) -> String {
    group_name_in(&std::fs::read_to_string("/etc/group").unwrap_or_default(), gid)
}

/// Why a device couldn't be opened: `denied` is a permission error (EACCES); `not_allowed` is EPERM, which in a container
/// means the device was mounted but not passed with `devices:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// EACCES.
    Denied,
    /// EPERM.
    NotAllowed,
    /// Something else.
    Other,
}

/// Turns a failed open of a device into the problem and the fix.
pub fn explain_access(d: &mut GpuDevice, why: Refusal, err: &str, container: bool, uid: u32, groups: &[u32]) {
    let mut who = format!("The server (user {uid}");
    if !groups.is_empty() {
        who.push_str(", groups ");
        who.push_str(&groups.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
    }
    who.push(')');
    let rw = |c: u8| c == b'6' || c == b'7';
    let mode = d.mode.as_bytes();
    let owner_rw = mode.len() == 4 && rw(mode[1]);
    let group_rw = mode.len() == 4 && rw(mode[2]);
    let denied = why == Refusal::Denied;
    match () {
        () if why == Refusal::NotAllowed && container => {
            d.problem = format!("The container can see {} but isn't allowed to use it.", d.path);
            d.fix = "Pass the device with devices: - /dev/dri:/dev/dri (not as a volume), then recreate the container."
                .into();
        }
        () if denied && d.group >= 0 && !group_rw => {
            d.problem = if owner_rw {
                format!("{who} can't open {}: only its owner may (permissions {}).", d.path, d.mode)
            } else {
                format!("{who} can't open {}: its permissions ({}) let nobody but root use it.", d.path, d.mode)
            };
            d.fix = format!(
                "On the host, let its group use it (sudo chmod g+rw {}, or the NAS's own setting for it), then add that group ({}).",
                d.path, d.group
            );
            if container {
                d.fix.push_str(&format!(" In the compose file: group_add: [\"{}\"].", d.group));
            }
        }
        () if denied && d.group >= 0 && container => {
            d.problem = format!("{who} isn't in group {}, which owns {}.", d.group, d.path);
            d.fix = format!(
                "Add the group's ID to the container: group_add: [\"{0}\"] in the compose file (or --group-add {0}), then recreate it.",
                d.group
            );
        }
        () if denied && d.group >= 0 => {
            d.problem = format!("{who} isn't in group {}, which owns {}.", d.group, d.path);
            d.fix = format!(
                "Add the server's user to that group (sudo usermod -aG {} <user>, often the render or video group), then restart the server.",
                group_name(d.group)
            );
        }
        () if denied => {
            d.problem = format!("{who} isn't allowed to open {}.", d.path);
            d.fix = "Give the server's user access to it (usually the render or video group).".into();
        }
        () => {
            d.problem = format!("It can't be opened: {err}");
        }
    }
}

/// Lists the graphics devices in `dev` (render nodes for VA-API and Quick Sync, NVIDIA's nodes, WSL's `dxg`) and whether the
/// server can open each, reading what the system says about them in `sys`. The folders are parameters so tests can point
/// them at folders of their own; paths are named as `/dev/...` whatever folder was read. Opening one is a few system calls,
/// no process.
#[cfg(unix)]
pub fn find_gpus_in(dev: &Path, sys: &Path) -> Vec<GpuDevice> {
    use std::os::unix::fs::MetadataExt as _;

    let sorted = |dir: &Path, keep: &dyn Fn(&str) -> bool| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| keep(n))
            .collect();
        v.sort();
        v
    };
    let mut paths: Vec<(String, std::path::PathBuf)> = Vec::new();
    for n in sorted(&dev.join("dri"), &|n| n.starts_with("renderD")) {
        paths.push((format!("/dev/dri/{n}"), dev.join("dri").join(n)));
    }
    for n in sorted(dev, &|n| n.strip_prefix("nvidia").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))) {
        paths.push((format!("/dev/{n}"), dev.join(n)));
    }
    if dev.join("dxg").exists() {
        paths.push(("/dev/dxg".into(), dev.join("dxg")));
    }
    let container = in_container();
    let (uid, groups) = (own_uid(), own_groups());
    let mut out = Vec::new();
    for (name, p) in paths {
        let mut d = GpuDevice::at(&name);
        if let Ok(st) = std::fs::metadata(&p) {
            d.mode = format!("{:04o}", st.mode() & 0o777);
            d.group = i64::from(st.gid());
        }
        if name.starts_with("/dev/dri/") {
            let base = p.file_name().and_then(|b| b.to_str()).unwrap_or_default();
            let sys_dir = sys.join("class").join("drm").join(base).join("device");
            if let Ok(b) = std::fs::read_to_string(sys_dir.join("vendor")) {
                d.vendor = vendor_of(&b).to_string();
            }
            if let Ok(link) = std::fs::read_link(sys_dir.join("driver")) {
                d.driver = link.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            }
            if d.vendor.is_empty() {
                d.vendor = vendor_of_driver(&d.driver).to_string();
            }
        } else if name.starts_with("/dev/nvidia") {
            d.vendor = "nvidia".into();
            d.driver = "nvidia".into();
        } else if name == "/dev/dxg" {
            d.vendor = "other".into();
            d.driver = "dxg".into();
        }
        match std::fs::OpenOptions::new().read(true).write(true).open(&p) {
            Ok(_) => d.usable = true,
            Err(e) => {
                let why = match e.raw_os_error() {
                    Some(13) => Refusal::Denied,
                    Some(1) => Refusal::NotAllowed,
                    _ => Refusal::Other,
                };
                explain_access(&mut d, why, &e.to_string(), container, uid, &groups);
            }
        }
        out.push(d);
    }
    out
}

/// The graphics devices of this machine: Linux and FreeBSD have them as files in `/dev`; Windows and macOS have no device
/// nodes to open, and their encoders are found by the test encode alone.
pub fn find_gpus() -> Vec<GpuDevice> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        find_gpus_in(Path::new("/dev"), Path::new("/sys"))
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        Vec::new()
    }
}

/// Chooses the render node for VA-API (and Quick Sync's device), by vendor: an NVIDIA node has no VA-API driver here, so
/// Intel and AMD come first. A node whose vendor isn't known (FreeBSD has no `/sys`) may be anyone's, so it is still tried,
/// after one known to match.
pub fn pick_render<'a>(devs: &'a [GpuDevice], vendor: &str) -> Option<&'a GpuDevice> {
    let rank = |d: &GpuDevice| -> i32 {
        if !vendor.is_empty() && !d.vendor.is_empty() && d.vendor != vendor {
            -1
        } else if !vendor.is_empty() && d.vendor.is_empty() {
            2
        } else if d.vendor == "intel" || d.vendor == "amd" {
            3
        } else if d.vendor.is_empty() || d.vendor == "other" {
            2
        } else {
            1
        }
    };
    let mut best: Option<&GpuDevice> = None;
    for d in devs {
        if !d.path.starts_with("/dev/dri/renderD") || !d.usable || rank(d) < 0 {
            continue;
        }
        if best.is_none_or(|b| rank(d) > rank(b)) {
            best = Some(d);
        }
    }
    best
}

fn problem_and_fix(d: &GpuDevice) -> String {
    format!("{} {}", d.problem, d.fix).trim().to_string()
}

/// Says why there is no usable render node (for VA-API, or `vendor`'s for Quick Sync), for the encoder's line in Settings.
pub fn why_no_render(devs: &[GpuDevice], vendor: &str, what: &str, container: bool) -> String {
    for d in devs {
        if d.path.starts_with("/dev/dri/renderD")
            && !d.usable
            && (vendor.is_empty() || d.vendor == vendor || d.vendor.is_empty())
        {
            return problem_and_fix(d);
        }
    }
    if !vendor.is_empty() && devs.iter().any(|d| d.path.starts_with("/dev/dri/renderD")) {
        return format!("No {what} graphics device was found.");
    }
    if devs.iter().any(|d| d.path == "/dev/dxg") {
        return "Only WSL's graphics device (/dev/dxg) is here, not a /dev/dri render node.".into();
    }
    if container {
        return "No graphics device was passed to the container: add devices: - /dev/dri:/dev/dri to the compose file."
            .into();
    }
    "No graphics device (/dev/dri/renderD*) was found: the graphics driver may not be loaded.".into()
}

/// Says why an encoder has no device to work with here; empty when it may have one (or this system can't tell before
/// trying). Where the devices are files, an encoder with nothing to run on isn't started at all: on a small machine each
/// test is a process that fails.
pub fn missing_device(vendor: &str, gpus: &[GpuDevice], container: bool, unix_gpu: bool) -> String {
    if !unix_gpu {
        return String::new();
    }
    match vendor {
        "vaapi" if pick_render(gpus, "").is_none() => why_no_render(gpus, "", "", container),
        "intel" if pick_render(gpus, "intel").is_none() => why_no_render(gpus, "intel", "Intel", container),
        "nvidia" => {
            // Under WSL, and Docker Desktop on Windows, NVIDIA's driver is reached through /dev/dxg.
            if gpus.iter().any(|d| d.path == "/dev/dxg" && d.usable) {
                return String::new();
            }
            if let Some(d) = gpus.iter().find(|d| d.path.starts_with("/dev/nvidia")) {
                return if d.usable { String::new() } else { problem_and_fix(d) };
            }
            if container {
                "No NVIDIA device is in the container: run it with the NVIDIA Container Toolkit (gpus: all).".into()
            } else {
                "No NVIDIA device (/dev/nvidia0) was found.".into()
            }
        }
        // AMF on Linux needs AMD's own driver; on an AMD chip, VA-API is the usual way.
        "amd" if pick_render(gpus, "amd").is_none() => why_no_render(gpus, "amd", "AMD", container),
        _ => String::new(),
    }
}

/// Puts the end of FFmpeg's error for a hardware encoder into plain words; empty when it isn't one of the known ones.
pub fn explain_encoder_error(vendor: &str, msg: &str, container: bool) -> String {
    let m = msg.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    let said = match vendor {
        "vaapi" => {
            if has(&[
                "va_opendriver() returns -1",
                "vainitialize failed",
                "failed to initialise vaapi connection",
                "unknown libva error",
            ]) {
                "The VA-API driver for this graphics chip isn't installed (intel-media-va-driver for Intel, mesa-va-drivers for AMD)."
            } else if has(&["no usable encoding profile", "no usable encoding entrypoint", "unsupported"]) {
                "The graphics chip or its driver can't encode H.264 with VA-API."
            } else if has(&["permission denied"]) {
                "The server isn't allowed to open the render node."
            } else {
                ""
            }
        }
        "intel" => {
            if has(&["error creating a mfx session", "mfx_err_unsupported", "no device available"]) {
                "Quick Sync couldn't start: this needs an Intel graphics chip with Intel's media driver and oneVPL runtime (intel-media-va-driver and libmfx-gen1.2 on Debian and Ubuntu)."
            } else if has(&["failed to initialise vaapi connection", "vainitialize failed"]) {
                "Intel's media driver isn't installed (intel-media-va-driver)."
            } else {
                ""
            }
        }
        "nvidia" => {
            if has(&["cannot load libcuda", "cannot load libnvidia-encode", "cannot load nvcuda"]) {
                if container {
                    "NVIDIA's driver isn't available in the container: run it with the NVIDIA Container Toolkit (gpus: all, with NVIDIA_DRIVER_CAPABILITIES including video)."
                } else {
                    "NVIDIA's driver isn't installed, or it's too old for this FFmpeg."
                }
            } else if has(&["no capable devices found", "no nvenc capable devices"]) {
                "No NVIDIA graphics card with a video encoder was found."
            } else if has(&["driver does not support the required nvenc api version", "minimum required nvidia driver"])
            {
                "NVIDIA's driver is too old for this FFmpeg: update the driver on the host."
            } else if has(&["openencodesessionex failed: out of memory", "incompatible client key"]) {
                "The card has no encoding session free: consumer cards allow only a few at once."
            } else {
                ""
            }
        }
        "amd" if has(&["dll amfrt", "libamfrt", "cannot load"]) => {
            "AMD's AMF runtime isn't installed (it comes with AMD's own driver)."
        }
        _ => "",
    };
    said.to_string()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dev(path: &str, vendor: &str, usable: bool) -> GpuDevice {
        GpuDevice { path: path.into(), vendor: vendor.into(), usable, group: -1, ..GpuDevice::default() }
    }

    /// Port of TestExplainAccess.
    #[test]
    fn a_refused_device_says_what_to_do() {
        let mut d =
            GpuDevice { path: "/dev/dri/renderD128".into(), group: 105, mode: "0660".into(), ..GpuDevice::default() };
        explain_access(&mut d, Refusal::Denied, "permission denied", true, 999, &[10]);
        assert!(d.problem.contains("user 999, groups 10") && d.problem.contains("group 105"), "{}", d.problem);
        assert!(d.fix.contains("group_add: [\"105\"]"), "{}", d.fix);

        // Outside a container the user is added to the group instead.
        let mut d =
            GpuDevice { path: "/dev/dri/renderD128".into(), group: 105, mode: "0660".into(), ..GpuDevice::default() };
        explain_access(&mut d, Refusal::Denied, "permission denied", false, 999, &[10]);
        assert!(!d.fix.contains("group_add") && d.fix.contains("usermod -aG"), "{}", d.fix);

        // Only its owner may open it: a group won't help until the host allows the group.
        let mut d =
            GpuDevice { path: "/dev/dri/renderD128".into(), group: 0, mode: "0600".into(), ..GpuDevice::default() };
        explain_access(&mut d, Refusal::Denied, "permission denied", true, 999, &[10]);
        assert!(d.problem.contains("only its owner") && d.fix.contains("chmod g+rw"), "{} / {}", d.problem, d.fix);
        let mut d =
            GpuDevice { path: "/dev/dri/renderD128".into(), group: 0, mode: "0000".into(), ..GpuDevice::default() };
        explain_access(&mut d, Refusal::Denied, "permission denied", true, 999, &[10]);
        assert!(d.problem.contains("nobody but root"), "{}", d.problem);

        // Mounted as a volume, not passed as a device.
        let mut d =
            GpuDevice { path: "/dev/dri/renderD128".into(), group: 105, mode: "0660".into(), ..GpuDevice::default() };
        explain_access(&mut d, Refusal::NotAllowed, "operation not permitted", true, 999, &[10]);
        assert!(d.fix.contains("devices:"), "{}", d.fix);

        // Anything else.
        let mut d = GpuDevice::at("/dev/dri/renderD128");
        explain_access(&mut d, Refusal::Other, "no such device", false, 1, &[]);
        assert_eq!(d.problem, "It can't be opened: no such device");
    }

    /// Port of TestPickRender.
    #[test]
    fn va_api_takes_intel_and_amd_nodes_first() {
        let mut devs = vec![
            dev("/dev/dri/renderD128", "nvidia", true),
            dev("/dev/dri/renderD129", "intel", true),
            dev("/dev/nvidia0", "nvidia", true),
        ];
        assert_eq!(
            pick_render(&devs, "").unwrap().path,
            "/dev/dri/renderD129",
            "VA-API should take Intel's node before NVIDIA's"
        );
        assert_eq!(pick_render(&devs, "intel").unwrap().path, "/dev/dri/renderD129");
        assert!(pick_render(&devs, "amd").is_none(), "no AMD node here");
        devs[1].usable = false;
        assert_eq!(pick_render(&devs, "").unwrap().path, "/dev/dri/renderD128", "only the NVIDIA node is left");
        // FreeBSD has no /sys to say whose a node is: it's still tried, after a known match.
        let mut unknown = vec![dev("/dev/dri/renderD128", "", true)];
        assert_eq!(
            pick_render(&unknown, "intel").unwrap().path,
            "/dev/dri/renderD128",
            "an unknown node should be tried for Quick Sync"
        );
        unknown.push(dev("/dev/dri/renderD129", "intel", true));
        assert_eq!(
            pick_render(&unknown, "intel").unwrap().path,
            "/dev/dri/renderD129",
            "a known Intel node comes first"
        );
    }

    /// Port of TestMissingDevice.
    #[test]
    fn an_encoder_with_nothing_to_run_on_says_why() {
        let denied = GpuDevice {
            path: "/dev/dri/renderD128".into(),
            vendor: "intel".into(),
            group: 105,
            problem: "The server isn't in group 105.".into(),
            fix: "group_add: [\"105\"]".into(),
            ..GpuDevice::default()
        };
        for vendor in ["vaapi", "intel"] {
            assert!(
                missing_device(vendor, std::slice::from_ref(&denied), true, true).contains("group_add"),
                "{vendor}"
            );
        }
        assert!(
            missing_device("nvidia", std::slice::from_ref(&denied), true, true).contains("NVIDIA Container Toolkit")
        );
        assert!(missing_device("vaapi", &[], true, true).contains("devices: - /dev/dri:/dev/dri"));
        assert!(missing_device("vaapi", &[dev("/dev/dxg", "other", true)], true, true).contains("/dev/dxg"));
        let ok = dev("/dev/dri/renderD128", "amd", true);
        assert_eq!(missing_device("vaapi", std::slice::from_ref(&ok), true, true), "", "an AMD node does VA-API");
        assert!(missing_device("intel", std::slice::from_ref(&ok), true, true).contains("No Intel"));
        assert_eq!(missing_device("nvidia", &[dev("/dev/nvidia0", "nvidia", true)], true, true), "");
        assert_eq!(
            missing_device("nvidia", &[dev("/dev/dxg", "other", true)], true, true),
            "",
            "WSL reaches NVIDIA through /dev/dxg"
        );
        assert_eq!(missing_device("vaapi", &[], true, false), "", "Windows and macOS can't tell before trying");
        assert!(missing_device("amd", &[dev("/dev/dri/renderD128", "intel", true)], false, true).contains("No AMD"));
        assert!(missing_device("nvidia", &[], false, true).contains("/dev/nvidia0"));
    }

    /// Port of TestExplainEncoderError.
    #[test]
    fn encoder_errors_are_put_in_plain_words() {
        for (vendor, msg, want) in [
            (
                "vaapi",
                "[AVHWDeviceContext @ 0x1] libva: va_openDriver() returns -1\nFailed to initialise VAAPI connection: -1 (unknown libva error).",
                "mesa-va-drivers",
            ),
            ("intel", "[AVHWDeviceContext @ 0x1] Error creating a MFX session: -9.", "libmfx-gen1.2"),
            ("nvidia", "[h264_nvenc @ 0x1] Cannot load libcuda.so.1", "Container Toolkit"),
            ("nvidia", "[h264_nvenc @ 0x1] No capable devices found", "No NVIDIA"),
            ("nvidia", "Driver does not support the required nvenc API version", "too old"),
            ("nvidia", "OpenEncodeSessionEx failed: out of memory (10)", "no encoding session"),
            ("amd", "DLL amfrt64.dll failed to open", "AMF runtime"),
            ("vaapi", "something else entirely", ""),
        ] {
            let got = explain_encoder_error(vendor, msg, true);
            assert!(if want.is_empty() { got.is_empty() } else { got.contains(want) }, "{vendor} {msg:?}: {got:?}");
        }
        assert!(
            explain_encoder_error("nvidia", "Cannot load libcuda.so.1", false).contains("too old"),
            "outside a container the driver is the host's"
        );
    }

    /// Port of TestDeviceArgsFollowTheDeviceFound.
    #[test]
    fn device_options_follow_the_device_found() {
        let d = Devices { vaapi: "/dev/dri/renderD129".into(), qsv: "/dev/dri/renderD129".into(), unix_gpu: true };
        let va = d.device_args("vaapi");
        assert_eq!(va, ["-vaapi_device", "/dev/dri/renderD129"]);
        assert_eq!(device_of(&va).as_deref(), Some("/dev/dri/renderD129"));
        let qsv = d.device_args("qsv");
        assert_eq!(qsv, ["-init_hw_device", "qsv=qs:hw,child_device=/dev/dri/renderD129"]);
        assert_eq!(device_of(&qsv).as_deref(), Some("/dev/dri/renderD129"));
        // Quick Sync on Windows needs no device.
        assert!(Devices { unix_gpu: false, ..d.clone() }.device_args("qsv").is_empty());
        // Intel's node first: FFmpeg's own choice is the same, and is left alone.
        assert!(Devices { qsv: DEFAULT_VAAPI_DEVICE.into(), ..d.clone() }.device_args("qsv").is_empty());
        assert!(d.device_args("nvenc").is_empty());
        let found = Devices::from_found(&[
            dev("/dev/dri/renderD128", "nvidia", true),
            dev("/dev/dri/renderD129", "intel", true),
        ]);
        assert_eq!((found.vaapi.as_str(), found.qsv.as_str()), ("/dev/dri/renderD129", "/dev/dri/renderD129"));
        assert_eq!(Devices::from_found(&[]).vaapi, DEFAULT_VAAPI_DEVICE);
    }

    #[test]
    fn groups_and_vendors_have_names() {
        let etc = "root:x:0:\nrender:x:105:willow\nvideo:x:44:\n";
        assert_eq!((group_name_in(etc, 105).as_str(), group_name_in(etc, 999).as_str()), ("render", "999"));
        assert_eq!(
            (vendor_of("0x8086\n"), vendor_of("0x1002"), vendor_of("0x10DE"), vendor_of("0x1af4"), vendor_of("")),
            ("intel", "amd", "nvidia", "other", "")
        );
        assert_eq!(
            (
                vendor_of_driver("xe"),
                vendor_of_driver("radeon"),
                vendor_of_driver("nouveau"),
                vendor_of_driver("virtio_gpu"),
                vendor_of_driver("")
            ),
            ("intel", "amd", "nvidia", "other", "")
        );
    }

    #[test]
    fn why_there_is_no_render_node() {
        assert!(why_no_render(&[], "", "", true).contains("devices: - /dev/dri:/dev/dri"));
        assert!(why_no_render(&[], "", "", false).contains("driver may not be loaded"));
        assert!(
            why_no_render(&[dev("/dev/dri/renderD128", "amd", true)], "intel", "Intel", false)
                .contains("No Intel graphics device")
        );
    }

    /// Port of TestFindGPUsIn: plain files stand in for device nodes, and opening one is refused the same way.
    #[cfg(unix)]
    #[test]
    fn the_devices_in_a_folder_are_listed() {
        use std::os::unix::fs::PermissionsExt as _;
        if own_uid() == 0 {
            return; // root opens anything
        }
        let (dev_dir, sys) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir_all(dev_dir.path().join("dri")).unwrap();
        for (name, mode) in [("renderD128", 0o000), ("renderD129", 0o660)] {
            let p = dev_dir.path().join("dri").join(name);
            std::fs::write(&p, b"").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::fs::write(dev_dir.path().join("nvidia0"), b"").unwrap();
        std::fs::write(dev_dir.path().join("nvidiactl"), b"").unwrap();
        let card = sys.path().join("class/drm/renderD129/device");
        std::fs::create_dir_all(&card).unwrap();
        std::fs::write(card.join("vendor"), "0x8086\n").unwrap();
        std::os::unix::fs::symlink("../../../bus/pci/drivers/i915", card.join("driver")).unwrap();

        let got = find_gpus_in(dev_dir.path(), sys.path());
        let paths: Vec<_> = got.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, ["/dev/dri/renderD128", "/dev/dri/renderD129", "/dev/nvidia0"], "nvidiactl isn't a card");
        let (locked, open) = (&got[0], &got[1]);
        assert!(
            !locked.usable
                && !locked.problem.is_empty()
                && locked.mode == "0000"
                && locked.group == i64::from(own_groups()[0]),
            "{locked:?}"
        );
        assert!(locked.problem.contains("nobody but root"), "mode 0000 says who may open it: {}", locked.problem);
        assert!(open.usable && open.vendor == "intel" && open.driver == "i915", "{open:?}");
        assert_eq!((got[2].vendor.as_str(), got[2].driver.as_str()), ("nvidia", "nvidia"));
        assert_eq!(pick_render(&got, "intel").unwrap().path, "/dev/dri/renderD129");
    }
}
