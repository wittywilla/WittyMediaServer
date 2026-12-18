// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The graphics devices in `/dev`, whether the server may open them, and what to change when it may not.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// A graphics device the server could use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuDevice {
    /// `/dev/dri/renderD128`, `/dev/nvidia0`, `/dev/dxg`.
    pub path: String,
    /// `intel`, `amd`, `nvidia` or `other`, when the system says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vendor: String,
    /// The kernel's driver: i915, xe, amdgpu, nvidia.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub driver: String,
    /// The group that owns it, -1 when not known.
    pub group: i64,
    /// Its permissions, such as `0660`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// The server opened it.
    pub usable: bool,
    /// Why it cannot be used, in plain words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
    /// What to do about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
}

/// Who the server runs as.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// The user's number, -1 when not known (not Linux).
    pub uid: i64,
    /// The groups it is in: its own first.
    pub groups: Vec<i64>,
}

impl Identity {
    /// Reads who this process is from `/proc/self/status`.
    pub fn current() -> Self {
        std::fs::read_to_string("/proc/self/status").map_or(Self { uid: -1, groups: Vec::new() }, |t| Self::parse(&t))
    }

    /// Reads the `Uid:`, `Gid:` and `Groups:` lines of a status file.
    pub fn parse(status: &str) -> Self {
        let first = |key: &str| {
            status
                .lines()
                .find_map(|l| l.strip_prefix(key))
                .and_then(|v| v.split_whitespace().next().and_then(|n| n.parse::<i64>().ok()))
        };
        let mut groups: Vec<i64> = first("Gid:").into_iter().collect();
        if let Some(more) = status.lines().find_map(|l| l.strip_prefix("Groups:")) {
            for g in more.split_whitespace().filter_map(|n| n.parse::<i64>().ok()) {
                if !groups.contains(&g) {
                    groups.push(g);
                }
            }
        }
        Self { uid: first("Uid:").unwrap_or(-1), groups }
    }
}

/// True when the server runs in a container.
pub fn in_container() -> bool {
    std::env::var("WITTY_DOCKER").is_ok_and(|v| v == "1") || crate::machine::info::in_container()
}

/// `intel`, `amd`, `nvidia` or `other` from a PCI vendor number; empty when there is none.
pub fn vendor_of(id: &str) -> &'static str {
    match id.trim().to_lowercase().as_str() {
        "" => "",
        "0x8086" => "intel",
        "0x1002" | "0x1022" => "amd",
        "0x10de" => "nvidia",
        _ => "other",
    }
}

/// The vendor a kernel driver implies.
pub fn vendor_of_driver(driver: &str) -> &'static str {
    match driver {
        "" => "",
        "i915" | "xe" => "intel",
        "amdgpu" | "radeon" => "amd",
        "nvidia" | "nouveau" => "nvidia",
        _ => "other",
    }
}

/// Looks for graphics devices on this machine.
pub fn find_gpus() -> Vec<GpuDevice> {
    find_gpus_in(Path::new("/dev"), Path::new("/sys"), in_container(), &Identity::current())
}

/// Looks for graphics devices under `dev` (`/dev`), reading their details from `sys` (`/sys`).
pub fn find_gpus_in(dev: &Path, sys: &Path, container: bool, who: &Identity) -> Vec<GpuDevice> {
    let list = |dir: &Path, keep: &dyn Fn(&str) -> bool| {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| keep(n))
            .collect();
        v.sort();
        v
    };
    let mut paths: Vec<(String, std::path::PathBuf)> = Vec::new();
    for n in list(&dev.join("dri"), &|n| n.starts_with("renderD")) {
        paths.push((format!("/dev/dri/{n}"), dev.join("dri").join(n)));
    }
    for n in list(dev, &|n| n.strip_prefix("nvidia").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))) {
        paths.push((format!("/dev/{n}"), dev.join(n)));
    }
    if dev.join("dxg").exists() {
        paths.push(("/dev/dxg".to_string(), dev.join("dxg")));
    }
    let mut out = Vec::new();
    for (name, p) in paths {
        let mut d = GpuDevice { path: name.clone(), group: -1, ..GpuDevice::default() };
        if let Ok(meta) = std::fs::metadata(&p) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::{MetadataExt, PermissionsExt};
                d.mode = format!("{:04o}", meta.permissions().mode() & 0o7777);
                d.group = i64::from(meta.gid());
            }
            #[cfg(not(unix))]
            let _ = meta;
        }
        if name.starts_with("/dev/dri/") {
            let card = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let sys_dir = sys.join("class/drm").join(card).join("device");
            if let Ok(v) = std::fs::read_to_string(sys_dir.join("vendor")) {
                d.vendor = vendor_of(&v).to_string();
            }
            if let Ok(link) = std::fs::read_link(sys_dir.join("driver")) {
                d.driver = link.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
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
                let code = e.raw_os_error();
                explain_access(
                    &mut d,
                    e.kind() == std::io::ErrorKind::PermissionDenied && code != Some(1),
                    code == Some(1),
                    &e.to_string(),
                    container,
                    who,
                );
            }
        }
        out.push(d);
    }
    out
}

/// Says in plain words why a device cannot be opened and what to change. `denied` is "not allowed" by the
/// permissions, `not_allowed` is "not allowed" by the container's rules.
pub fn explain_access(
    d: &mut GpuDevice,
    denied: bool,
    not_allowed: bool,
    error: &str,
    container: bool,
    who: &Identity,
) {
    let mut me = format!("The server (user {}", who.uid);
    if !who.groups.is_empty() {
        let g: Vec<String> = who.groups.iter().map(ToString::to_string).collect();
        me.push_str(&format!(", groups {}", g.join(",")));
    }
    me.push(')');
    let rw = |c: u8| c == b'6' || c == b'7';
    let m = d.mode.as_bytes();
    let owner_rw = m.len() == 4 && rw(m[1]);
    let group_rw = m.len() == 4 && rw(m[2]);
    let path = d.path.clone();
    let group = d.group;
    if not_allowed && container {
        d.problem = format!("The container can see {path} but isn't allowed to use it.");
        d.fix =
            "Pass the device with devices: - /dev/dri:/dev/dri (not as a volume), then recreate the container.".into();
    } else if denied && group >= 0 && !group_rw {
        d.problem = if owner_rw {
            format!("{me} can't open {path}: only its owner may (permissions {}).", d.mode)
        } else {
            format!("{me} can't open {path}: its permissions ({}) let nobody but root use it.", d.mode)
        };
        d.fix = format!(
            "On the host, let its group use it (sudo chmod g+rw {path}, or the NAS's own setting for it), then add that group ({group})."
        );
        if container {
            d.fix.push_str(&format!(" In the compose file: group_add: [\"{group}\"]."));
        }
    } else if denied && group >= 0 && container {
        d.problem = format!("{me} isn't in group {group}, which owns {path}.");
        d.fix = format!(
            "Add the group's ID to the container: group_add: [\"{group}\"] in the compose file (or --group-add {group}), then recreate it."
        );
    } else if denied && group >= 0 {
        d.problem = format!("{me} isn't in group {group}, which owns {path}.");
        d.fix = format!(
            "Add the server's user to that group (sudo usermod -aG {group} <user>, often the render or video group), then restart the server."
        );
    } else if denied {
        d.problem = format!("{me} isn't allowed to open {path}.");
        d.fix = "Give the server's user access to it (usually the render or video group).".into();
    } else {
        d.problem = format!("It can't be opened: {error}");
    }
}

/// The best usable render node for a vendor (`""` for any): Intel and AMD first, then unknown ones.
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

/// Says why there is no render node to use.
pub fn why_no_render(devs: &[GpuDevice], vendor: &str, what: &str, container: bool) -> String {
    for d in devs {
        if d.path.starts_with("/dev/dri/renderD")
            && !d.usable
            && (vendor.is_empty() || d.vendor == vendor || d.vendor.is_empty())
        {
            return format!("{} {}", d.problem, d.fix).trim().to_string();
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

/// Says why an encoder test failed, from FFmpeg's message; empty when it is not a known cause.
pub fn explain_encoder_error(vendor: &str, msg: &str, container: bool) -> String {
    let m = msg.to_lowercase();
    let has = |s: &[&str]| s.iter().any(|x| m.contains(x));
    let say = |s: &str| s.to_string();
    match vendor {
        "vaapi" => {
            if has(&[
                "va_opendriver() returns -1",
                "vainitialize failed",
                "failed to initialise vaapi connection",
                "unknown libva error",
            ]) {
                return say(
                    "The VA-API driver for this graphics chip isn't installed (intel-media-va-driver for Intel, mesa-va-drivers for AMD).",
                );
            }
            if has(&["no usable encoding profile", "no usable encoding entrypoint", "unsupported"]) {
                return say("The graphics chip or its driver can't encode H.264 with VA-API.");
            }
            if has(&["permission denied"]) {
                return say("The server isn't allowed to open the render node.");
            }
        }
        "intel" => {
            if has(&["error creating a mfx session", "mfx_err_unsupported", "no device available"]) {
                return say(
                    "Quick Sync couldn't start: this needs an Intel graphics chip with Intel's media driver and oneVPL runtime (intel-media-va-driver and libmfx-gen1.2 on Debian and Ubuntu).",
                );
            }
            if has(&["failed to initialise vaapi connection", "vainitialize failed"]) {
                return say("Intel's media driver isn't installed (intel-media-va-driver).");
            }
        }
        "nvidia" => {
            if has(&["cannot load libcuda", "cannot load libnvidia-encode", "cannot load nvcuda"]) {
                return if container {
                    say(
                        "NVIDIA's driver isn't available in the container: run it with the NVIDIA Container Toolkit (gpus: all, with NVIDIA_DRIVER_CAPABILITIES including video).",
                    )
                } else {
                    say("NVIDIA's driver isn't installed, or it's too old for this FFmpeg.")
                };
            }
            if has(&["no capable devices found", "no nvenc capable devices"]) {
                return say("No NVIDIA graphics card with a video encoder was found.");
            }
            if has(&["driver does not support the required nvenc api version", "minimum required nvidia driver"]) {
                return say("NVIDIA's driver is too old for this FFmpeg: update the driver on the host.");
            }
            if has(&["openencodesessionex failed: out of memory", "incompatible client key"]) {
                return say("The card has no encoding session free: consumer cards allow only a few at once.");
            }
        }
        "amd" if has(&["dll amfrt", "libamfrt", "cannot load"]) => {
            return say("AMD's AMF runtime isn't installed (it comes with AMD's own driver).");
        }
        _ => {}
    }
    String::new()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    fn dev(path: &str, vendor: &str, usable: bool) -> GpuDevice {
        GpuDevice {
            path: path.into(),
            vendor: vendor.into(),
            usable,
            group: 44,
            mode: "0660".into(),
            ..GpuDevice::default()
        }
    }

    #[test]
    fn who_is_read_from_the_status_file() {
        let me =
            Identity::parse("Name:\tx\nUid:\t1000\t1000\t1000\t1000\nGid:\t100\t100\t100\t100\nGroups:\t100 44 105\n");
        assert_eq!(me, Identity { uid: 1000, groups: vec![100, 44, 105] });
        assert_eq!(Identity::parse("").uid, -1);
    }

    #[test]
    fn vendors() {
        assert_eq!(
            (vendor_of("0x8086\n"), vendor_of("0x10DE"), vendor_of("0x1002"), vendor_of("0xabcd"), vendor_of("")),
            ("intel", "nvidia", "amd", "other", "")
        );
        assert_eq!(
            (vendor_of_driver("xe"), vendor_of_driver("nouveau"), vendor_of_driver("virtio"), vendor_of_driver("")),
            ("intel", "nvidia", "other", "")
        );
    }

    #[test]
    fn devices_are_found_in_a_folder() {
        let root = tempfile::tempdir().unwrap();
        let (dev_dir, sys) = (root.path().join("dev"), root.path().join("sys"));
        std::fs::create_dir_all(dev_dir.join("dri")).unwrap();
        std::fs::write(dev_dir.join("dri/renderD128"), "").unwrap();
        std::fs::write(dev_dir.join("dri/card0"), "").unwrap();
        std::fs::write(dev_dir.join("nvidia0"), "").unwrap();
        std::fs::write(dev_dir.join("nvidiactl"), "").unwrap();
        std::fs::create_dir_all(sys.join("class/drm/renderD128/device")).unwrap();
        std::fs::write(sys.join("class/drm/renderD128/device/vendor"), "0x8086\n").unwrap();
        let found = find_gpus_in(&dev_dir, &sys, false, &Identity { uid: 1000, groups: vec![100] });
        let paths: Vec<_> = found.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, vec!["/dev/dri/renderD128", "/dev/nvidia0"]);
        assert_eq!((found[0].vendor.as_str(), found[0].usable), ("intel", true));
        assert_eq!(found[1].vendor, "nvidia");
    }

    #[cfg(unix)]
    #[test]
    fn a_device_that_cannot_be_opened_says_what_to_change() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("dri")).unwrap();
        let p = root.path().join("dri/renderD128");
        std::fs::write(&p, "").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::OpenOptions::new().read(true).write(true).open(&p).is_ok() {
            return; // running as root: nothing is ever denied
        }
        let found = find_gpus_in(root.path(), root.path(), false, &Identity { uid: 1000, groups: vec![100] });
        assert!(!found[0].usable);
        assert!(
            found[0].problem.contains("can't open /dev/dri/renderD128") && found[0].fix.contains("chmod"),
            "{:?}",
            found[0]
        );
    }

    #[test]
    fn access_problems_are_explained_for_containers_and_hosts() {
        let who = Identity { uid: 1000, groups: vec![100] };
        let mut d = dev("/dev/dri/renderD128", "intel", false);
        explain_access(&mut d, true, false, "", true, &who);
        assert!(d.problem.contains("isn't in group 44") && d.fix.contains("group_add: [\"44\"]"));
        let mut d = dev("/dev/dri/renderD128", "intel", false);
        explain_access(&mut d, true, false, "", false, &who);
        assert!(d.fix.contains("usermod -aG"));
        let mut d = dev("/dev/dri/renderD128", "intel", false);
        d.mode = "0600".into();
        explain_access(&mut d, true, false, "", false, &who);
        assert!(d.problem.contains("only its owner may") && d.fix.contains("chmod g+rw"));
        let mut d = dev("/dev/dri/renderD128", "intel", false);
        explain_access(&mut d, false, true, "", true, &who);
        assert!(d.problem.contains("isn't allowed to use it"));
        let mut d = dev("/dev/dri/renderD128", "intel", false);
        explain_access(&mut d, false, false, "no such device", false, &who);
        assert_eq!(d.problem, "It can't be opened: no such device");
    }

    #[test]
    fn the_best_render_node_is_picked() {
        let devs = vec![
            dev("/dev/dri/renderD128", "nvidia", true),
            dev("/dev/dri/renderD129", "intel", true),
            dev("/dev/nvidia0", "nvidia", true),
        ];
        assert_eq!(pick_render(&devs, "").unwrap().path, "/dev/dri/renderD129");
        assert_eq!(pick_render(&devs, "nvidia").unwrap().path, "/dev/dri/renderD128");
        assert!(pick_render(&devs, "amd").is_none());
        assert!(pick_render(&[dev("/dev/dri/renderD128", "intel", false)], "").is_none());
    }

    #[test]
    fn why_there_is_no_render_node() {
        assert!(why_no_render(&[], "", "", true).contains("devices: - /dev/dri:/dev/dri"));
        assert!(why_no_render(&[], "", "", false).contains("driver may not be loaded"));
        assert!(why_no_render(&[dev("/dev/dxg", "other", true)], "", "", false).contains("WSL"));
        assert_eq!(
            why_no_render(&[dev("/dev/dri/renderD128", "nvidia", true)], "intel", "Intel", false),
            "No Intel graphics device was found."
        );
        let mut bad = dev("/dev/dri/renderD128", "intel", false);
        bad.problem = "Nope.".into();
        bad.fix = "Fix it.".into();
        assert_eq!(why_no_render(&[bad], "", "", false), "Nope. Fix it.");
    }

    #[test]
    fn encoder_errors_are_explained() {
        assert!(
            explain_encoder_error("vaapi", "libva: va_openDriver() returns -1", false)
                .contains("intel-media-va-driver")
        );
        assert!(explain_encoder_error("intel", "Error creating a MFX session: -9", false).contains("Quick Sync"));
        assert!(explain_encoder_error("nvidia", "Cannot load libcuda.so.1", true).contains("NVIDIA Container Toolkit"));
        assert!(explain_encoder_error("nvidia", "Cannot load libcuda.so.1", false).contains("too old"));
        assert!(explain_encoder_error("nvidia", "No capable devices found", false).contains("No NVIDIA graphics card"));
        assert!(explain_encoder_error("amd", "DLL amfrt64.dll failed to open", false).contains("AMF"));
        assert_eq!(explain_encoder_error("nvidia", "something new", false), "");
    }
}
