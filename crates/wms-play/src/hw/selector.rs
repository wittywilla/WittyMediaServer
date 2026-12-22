// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The [`EncoderSelector`] with hardware: picks, for each start of FFmpeg, the encoder and what the graphics chip does
//! (LIB2-054 to 056, 063, 069, 070).
//!
//! What it knows comes from the start-up tests, run once in the background ([`HardwareSelector::start`]) and kept: which
//! encoders pass a tiny real job, which can keep to a bitrate limit, which pipelines and HDR mapping work. Before they finish
//! nothing counts as working, so everything is converted on the processor, as in 0.9. Nothing polls afterwards: the answers
//! sit in memory until the next start.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use wms_media::hw::decoders::{ask, parse_filters};
use wms_media::hw::{
    EncoderPlan, Graphics, HW_ENCODERS, HwStatus, Machine, Probe, ProbeOptions, Profile, VaInfo, encoder_cap,
    graphics_status, hw_encoder, plan_for, probe_hardware,
};

use super::paths::{GpuPath, TONEMAP_ID, hints, path_list, probe_paths};
use crate::hls::{
    ChoiceRequest, Config, EncoderChoice, EncoderSelector, EncoderStatus, GpuPipe, HardwareReport, HdrRange, HwChoice,
    Level, is_hardware,
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct State {
    probe: Option<Probe>,
    paths: Vec<GpuPath>,
    done: bool,
}

struct Shared {
    /// The encoders this FFmpeg has.
    compiled: BTreeSet<String>,
    state: RwLock<State>,
    /// Jobs running on each hardware encoder.
    running: Mutex<HashMap<String, usize>>,
    /// Kinds of job that failed on the chip before they made anything.
    failed: Mutex<HashSet<String>>,
    /// Paths the owner turned off in Settings.
    off: RwLock<HashSet<String>>,
    started: AtomicBool,
}

/// The encoder selector that uses the graphics chip where the start-up tests found that it works. Cheap to clone: clones share
/// what was found, so the server keeps one for Settings and gives another to the engine's [`Config`].
#[derive(Clone)]
pub struct HardwareSelector {
    shared: Arc<Shared>,
}

impl HardwareSelector {
    /// A selector for an FFmpeg that has these encoders (`wms_media::Tools::encoders`). Nothing has been tested yet, so it
    /// chooses software until [`HardwareSelector::start`] has finished (or [`HardwareSelector::set_results`] is called).
    pub fn new(compiled: BTreeSet<String>) -> HardwareSelector {
        let state = State { paths: path_list(), ..State::default() };
        HardwareSelector {
            shared: Arc::new(Shared {
                compiled,
                state: RwLock::new(state),
                running: Mutex::new(HashMap::new()),
                failed: Mutex::new(HashSet::new()),
                off: RwLock::new(HashSet::new()),
                started: AtomicBool::new(false),
            }),
        }
    }

    /// A selector for the FFmpeg `tools` found.
    pub fn from_tools(tools: &wms_media::Tools) -> HardwareSelector {
        HardwareSelector::new(tools.encoders.clone())
    }

    /// Starts the tests in the background, once (a second call does nothing and says false): the graphics devices, `vainfo`,
    /// each compiled hardware encoder with a tiny real job (and with a bitrate limit on Intel and VA-API), then the pipelines
    /// and HDR mapping. The server calls this at start when a hardware encoder is turned on, else when Settings first asks:
    /// on a small machine every test is a process that starts up, looks for a device and fails. Needs a running tokio runtime.
    pub fn start(&self, ffmpeg: PathBuf, opts: ProbeOptions) -> bool {
        if self.shared.started.swap(true, Ordering::SeqCst) {
            return false;
        }
        let me = self.clone();
        tokio::spawn(async move {
            let probe = probe_hardware(&ffmpeg, &me.shared.compiled, &opts).await;
            let filters = ask(&ffmpeg, "-filters", parse_filters).await;
            let paths =
                probe_paths(&ffmpeg, &probe, &filters, me.shared.compiled.contains("libx264"), &opts.limits).await;
            me.set_results(probe, paths);
            let g = me.graphics();
            tracing::info!(target: "transcode", "graphics: {}", g.line());
        });
        true
    }

    /// Gives the results of the tests, and marks the testing finished.
    pub fn set_results(&self, probe: Probe, paths: Vec<GpuPath>) {
        let mut st = self.shared.state.write().unwrap_or_else(PoisonError::into_inner);
        *st = State { probe: Some(probe), paths, done: true };
    }

    /// The owner's choice of paths not to use (`gpuPathsOff`), for streams started from now on.
    pub fn set_paths_off<I: IntoIterator<Item = S>, S: AsRef<str>>(&self, ids: I) {
        let off = ids.into_iter().map(|s| s.as_ref().trim().to_string()).filter(|s| !s.is_empty()).collect();
        *self.shared.off.write().unwrap_or_else(PoisonError::into_inner) = off;
    }

    /// Every hardware encoder and what its test said, and whether the testing has finished (Settings shows the rest as
    /// still being tested).
    pub fn hardware_status(&self) -> (Vec<HwStatus>, bool) {
        let st = self.shared.state.read().unwrap_or_else(PoisonError::into_inner);
        let list = HW_ENCODERS
            .iter()
            .map(|e| {
                st.probe
                    .as_ref()
                    .and_then(|p| p.status_of(e.name))
                    .cloned()
                    .unwrap_or_else(|| HwStatus::new(*e, self.shared.compiled.contains(e.name)))
            })
            .collect();
        (list, st.done)
    }

    /// Every other way of using the chip, with whether the owner turned it off.
    pub fn gpu_paths(&self) -> Vec<GpuPath> {
        let st = self.shared.state.read().unwrap_or_else(PoisonError::into_inner);
        let off = self.shared.off.read().unwrap_or_else(PoisonError::into_inner);
        st.paths
            .iter()
            .cloned()
            .map(|mut p| {
                p.off = off.contains(p.id);
                p
            })
            .collect()
    }

    /// Whether a path was tested here, works, and isn't turned off.
    pub fn path_works(&self, id: &str) -> bool {
        let working = self
            .shared
            .state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .paths
            .iter()
            .any(|p| p.id == id && p.working);
        working && !self.shared.off.read().unwrap_or_else(PoisonError::into_inner).contains(id)
    }

    /// What the chip does at a glance, for Settings and the log.
    pub fn graphics(&self) -> Graphics {
        let st = self.shared.state.read().unwrap_or_else(PoisonError::into_inner);
        let probe = st.probe.clone().unwrap_or_default();
        graphics_status(&probe, st.done, cfg!(any(target_os = "linux", target_os = "freebsd")))
    }

    /// What `vainfo` said, when it was run.
    pub fn vainfo(&self) -> Option<VaInfo> {
        self.shared.state.read().unwrap_or_else(PoisonError::into_inner).probe.as_ref().and_then(|p| p.vainfo.clone())
    }

    /// Jobs running on a hardware encoder now.
    pub fn running(&self, encoder: &str) -> usize {
        lock(&self.shared.running).get(encoder).copied().unwrap_or(0)
    }

    /// An encoder runs as many jobs as it can (NVENC's 8): a job past that would fail to start, so the next encoder, or the
    /// processor, is given it instead (LIB2-055).
    pub fn at_cap(&self, encoder: &str) -> bool {
        encoder_cap(encoder).is_some_and(|limit| self.running(encoder) >= limit)
    }

    /// This FFmpeg has the encoder, and it passed its test here.
    fn working(&self, encoder: &str) -> bool {
        self.shared.compiled.contains(encoder)
            && self
                .shared
                .state
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .probe
                .as_ref()
                .and_then(|p| p.status_of(encoder))
                .is_some_and(|s| s.working)
    }

    /// It was found unable to keep to a bitrate limit here.
    fn no_cap(&self, encoder: &str) -> bool {
        self.shared
            .state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .probe
            .as_ref()
            .and_then(|p| p.status_of(encoder))
            .is_some_and(|s| s.no_cap)
    }

    /// The first encoder the owner allows that works here (and keeps to a limit when there is one), else libx264, libopenh264
    /// or, as a last resort, mpeg4. An FFmpeg whose encoders weren't read is taken to have libx264.
    fn pick<'a>(&'a self, allowed: &'a [String], capped: bool) -> &'a str {
        if let Some(n) = allowed.iter().find(|n| is_hardware(n) && self.working(n) && (!capped || !self.no_cap(n))) {
            return n;
        }
        let have = |n: &str| self.shared.compiled.contains(n);
        if have("libx264") || self.shared.compiled.is_empty() {
            "libx264"
        } else if have("libopenh264") {
            "libopenh264"
        } else {
            "mpeg4"
        }
    }

    fn plan(&self, name: &str, req: &ChoiceRequest<'_>, preset: &str) -> EncoderChoice {
        let devices = self
            .shared
            .state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .probe
            .as_ref()
            .map(|p| p.devices.clone())
            .unwrap_or_default();
        let profile = Profile {
            preset,
            crf: req.quality.crf,
            cap_rate: req.source.cap_rate.as_deref(),
            video_args: &req.quality.video_args,
            ..Profile::default()
        };
        choice_of(plan_for(name, &profile, &devices))
    }

    fn software_hevc(&self, req: &ChoiceRequest<'_>) -> HwChoice {
        let ten = req.source.pix_fmt.contains("10") || req.source.pix_fmt.contains("12");
        let mut enc = EncoderChoice::software("hevc", req.quality, req.preset, ten && req.source.tone_map.is_none());
        if let Some(rate) = req.source.cap_rate.as_deref() {
            let profile = Profile { cap_rate: Some(rate), video_args: &req.quality.video_args, ..Profile::default() };
            enc.args = wms_media::hw::encoders::cap_args("libx265", &enc.args, &profile);
        }
        HwChoice { encoder: enc, pipe: None, placebo: false, level: req.level, key: None }
    }
}

fn choice_of(p: EncoderPlan) -> EncoderChoice {
    EncoderChoice { codec: p.name, args: p.args, input_args: p.input_args, pix_fmt: p.pix_fmt, upload: p.upload }
}

fn tone_word(r: Option<HdrRange>) -> &'static str {
    match r {
        Some(HdrRange::Pq) => "pq",
        Some(HdrRange::Hlg) => "hlg",
        None => "",
    }
}

impl EncoderSelector for HardwareSelector {
    /// Port of `chooseHW`: the encoder at this level, the next one when it is at its limit of jobs, then what the chip does.
    fn choose(&self, req: &ChoiceRequest<'_>) -> HwChoice {
        let target = if req.source.target_codec.is_empty() { "h264" } else { req.source.target_codec.as_str() };
        if target == "hevc" {
            return self.software_hevc(req);
        }
        let capped = req.source.cap_rate.is_some();
        // At the last level nothing of the chip's is used.
        let mut allowed: Vec<String> = if req.level >= Level::Software { Vec::new() } else { req.quality.hw.clone() };
        let profile_preset = req.quality.preset.as_deref().unwrap_or("");
        let mut name = self.pick(&allowed, capped).to_string();
        // An encoder at its limit of jobs gives way to the next one the owner allows.
        while is_hardware(&name) && self.at_cap(&name) && allowed.contains(&name) {
            allowed.retain(|n| *n != name);
            name = self.pick(&allowed, capped).to_string();
        }
        let mut enc = self.plan(&name, req, profile_preset);
        if let Some(preset) =
            req.preset.filter(|p| !p.is_empty()).filter(|_| name == "libx264" && req.quality.video_args.is_empty())
        {
            enc = self.plan(&name, req, preset);
        }
        let mut c = HwChoice { encoder: enc, pipe: None, placebo: false, level: req.level, key: None };
        let src = &req.source;
        if req.level != Level::Gpu || src.cpu_only || (src.codec.is_empty() && src.tone_map.is_none()) {
            return c;
        }
        let key = [name.as_str(), &src.codec, &src.pix_fmt, tone_word(src.tone_map), if src.subs { "y" } else { "n" }]
            .join("|");
        if lock(&self.shared.failed).contains(&key) {
            return c;
        }
        c.key = Some(key);
        if !src.codec.is_empty() {
            let st = self.shared.state.read().unwrap_or_else(PoisonError::into_inner);
            let h = st.probe.as_ref().map(|p| hints(p, &src.codec, &src.pix_fmt)).unwrap_or_default();
            drop(st);
            if let Some(pipe) = GpuPipe::for_encoder(&name, &src.codec, &src.pix_fmt, &h) {
                let filter_ok = src
                    .video_filter
                    .as_deref()
                    .is_none_or(|f| f.is_empty() || !pipe.on_chip() || pipe.deinterlace(f).is_some());
                if self.path_works(pipe.id) && filter_ok {
                    c.pipe = Some(pipe);
                }
            }
        }
        // libplacebo needs the Vulkan device as the filters' device, which VA-API's upload needs too.
        if src.tone_map.is_some() && name != "h264_vaapi" {
            c.placebo = self.path_works(TONEMAP_ID);
        }
        if c.pipe.is_none() && !c.placebo {
            c.key = None;
        }
        c
    }

    fn started(&self, encoder: &str) {
        if is_hardware(encoder) {
            *lock(&self.shared.running).entry(encoder.to_string()).or_insert(0) += 1;
        }
    }

    fn ended(&self, encoder: &str) {
        if is_hardware(encoder)
            && let Some(n) = lock(&self.shared.running).get_mut(encoder)
        {
            *n = n.saturating_sub(1);
        }
    }

    fn forget(&self, key: &str) {
        lock(&self.shared.failed).insert(key.to_string());
    }

    fn report(&self) -> Option<HardwareReport> {
        let (list, done) = self.hardware_status();
        let encoders = list
            .into_iter()
            .map(|s| EncoderStatus {
                name: s.encoder.name.to_string(),
                label: s.encoder.label.to_string(),
                compiled: s.compiled,
                working: s.working,
                no_cap: s.no_cap,
                cap_reason: s.cap_reason,
                reason: s.reason,
                at_cap: self.at_cap(s.encoder.name),
            })
            .collect();
        Some(HardwareReport { done, encoders })
    }
}

/// Sets the engine up for this machine: this selector, whether the machine is small (conversions held to 1080 lines), and
/// the processors the process may use and the machine has (the threads FFmpeg is given).
pub fn configure(cfg: &mut Config, selector: &HardwareSelector, machine: &Machine) {
    cfg.selector = Arc::new(selector.clone());
    let small = machine.class.is_small();
    // Nobody said how many at once: by the computer, and each conversion by its size (see hls::places).
    if cfg.max_transcodes == 0 {
        cfg.max_transcodes = crate::hls::places(machine, None);
        cfg.grows = Some(*machine);
    }
    cfg.small_machine = Arc::new(move || small);
    cfg.cpus = u32::try_from(machine.cores).unwrap_or(1);
    cfg.host_cpus = u32::try_from(machine.host_cores).unwrap_or(cfg.cpus);
}

/// The label of an encoder for a person.
pub fn encoder_label(name: &str) -> &str {
    hw_encoder(name).map_or(name, |e| e.label)
}
