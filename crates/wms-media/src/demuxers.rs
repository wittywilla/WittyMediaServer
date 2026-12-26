// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which endings the server's FFmpeg reads: its readers (demuxers) and the endings each names. FFmpeg lists its readers
//! in one start. Their endings are known here, and asking about one that isn't takes a start of its own, so the caller
//! keeps the answer for as long as the build is the same ([`Tools::build`]).

use std::collections::BTreeSet;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::formats::LIBRARY_FORMATS;
use crate::proc::{self, RunOptions};
use crate::tools::Tools;

/// The endings FFmpeg 9.0 names for its readers: `name:ending,ending`, with nothing after the colon where it names none.
/// Only a reader that isn't here is asked about: a start of FFmpeg for each of three hundred would hold up a server's
/// first scan, by minutes on a small machine.
const KNOWN: &str = concat!(
    "3dostr:str 4xm: aa:aa aac:aac aax:aax ac3:ac3 ac4:ac4 ace: acm:acm act: adp:adp,dtk ads:ads,ss2 adx:adx ",
    "aea:aea afc:afc aiff: aix:aix alias_pix: alp: amr: amrnb: amrwb: anm: apac:apc apc: ape:ape,apl,mac apm: ",
    "apng: aptx:aptx aptx_hd:aptxhd apv:apv aqtitle:aqt argo_asf: argo_brp: argo_cvg: asf: asf_o: ass: ast:ast ",
    "au: av1:obu avi:avi avr:avr avs: avs2:avs,avs2 avs3:avs3 bethsoftvid: bfi: bfstm:bfstm,bcstm bink: ",
    "binka:binka bit:bit bmp_pipe: bmv:bmv boa: bonk:bonk brender_pix: brstm:brstm c93: caf: cavsvideo:avs ",
    "cdg:cdg cdxl:cdxl,xl cine: codec2:c2 codec2raw: cri_pipe: daud:302,daud dcstr:str dds_pipe: derf:adp dfa: ",
    "dfpwm:dfpwm dhav:dav dirac: dnxhd: dpx_pipe: dsf: dsicin: dss:dss dts:dts dtshd:dtshd dvbsub: dvbtxt: ",
    "dv:dv,dif dxa: ea: eac3:eac3,ec3 ea_cdata:cdata epaf:paf,fap evc:evc exr_pipe: film_cpk: filmstrip:flm fits: ",
    "flac:flac flic: flv:flv frm: fsb:fsb fwse:fwse g722:g722,722 g723_1:tco,rco,g723_1 g726: g726le: g728:g728 ",
    "g729:g729 gdv: gem_pipe: genh:genh gif:gif gif_pipe: gsm:gsm gxf: h261:h261 h263: h264:h26l,h264,264,avc ",
    "hca:hca hcom: hdr_pipe: hevc:hevc,h265,265 hnm: hxvs:264,265 iamf:iamf ico: idcin: iff: ifv:ifv ilbc: ",
    "ingenient:cgi ipmovie: ipu:ipu ircam:sf,ircam iss: iv8: ivf: ivr:ivr j2k_pipe: jacosub: jpegls_pipe: ",
    "jpeg_pipe: jpegxl_anim:jxl jpegxl_pipe: jpegxs_pipe: jv: kux:kux kvag: laf:laf lc3:lc3 libgme: ",
    "libopenmpt:669,amf,ams,dbm,digi,dmf,dsm,dtm,far,gdm,ice,imf,it,j2b,m15,mdl,med,mmcmp,mms,mo3,mod,mptm,mt2,mtm,nst,okt,plm,ppm,psm,pt36,ptm,s3m,sfx,sfx2,st26,stk,stm,stp,ult,umx,wow,xm,xpk ",
    "live_flv:flv lmlm4: loas: lrc: luodat:dat lvf:lvf lxf: m4v:m4v matroska,webm:mkv,mk3d,mka,mks,webm mca:mca ",
    "mcc:mcc mgsts: microdvd: mjpeg_2000:j2k mjpeg:mjpg,mjpeg,mpo mlp:mlp mlv: mm: mmf: mods:mods moflex:moflex ",
    "mov,mp4,m4a,3gp,3g2,mj2:mov,mp4,m4a,3gp,3g2,mj2,psp,m4v,m4b,ism,ismv,isma,f4v,avif,heic,heif ",
    "mp3:mp2,mp3,m2a,mpa mpc8: mpc:mpc mpeg: mpegts: mpegtsraw: mpegvideo: mpjpeg:mjpg mpl2:txt,mpl2 mpsub:sub ",
    "msf:msf msnwctcp: msp: mtaf:mtaf mtv: musx:musx mv: mvi:mvi mxf: mxg:mxg nc:v nistsphere:nist,sph nsp:nsp ",
    "nsv: nut:nut nuv: obu:obu ogg:ogg oma:oma,omg,aa3 osq:osq paf: pam_pipe: pbm_pipe: pcx_pipe: pdv:pdv ",
    "pfm_pipe: pgm_pipe: pgmyuv_pipe: pgx_pipe: phm_pipe: photocd_pipe: pictor_pipe: pjs:pjs pmp: png_pipe: ",
    "pp_bnk: ppm_pipe: psd_pipe: psxstr: pva: pvf:pvf qcp: qdraw_pipe: qoa:qoa qoi_pipe: r3d: rcwt: realtext:rt ",
    "redspark:rsd rka:rka rl2: rm: roq: rpl: rsd:rsd rso:rso s337m: sami:smi,sami sbc:sbc,msbc sbg:sbg scc:scc ",
    "scd: sdns:sdns sdr2:sdr2 sds:sds sdx:sdx ser:ser sga:sga sgi_pipe: shn:shn siff:vb,son simbiosis_imx:imx ",
    "sln:sln smjpeg:mjpg smk: smush: sol: sox: spdif: srt: stl:stl subviewer1:sub subviewer:sub sunrast_pipe: ",
    "sup:sup svag:svag svs:svs swf: tak:tak tedcaptions: thp: tiertexseq: tiff_pipe: tmv: truehd:thd tta:tta txd: ",
    "ty:ty,ty+ usm:usm vag:vag vbn_pipe: vc1test:rcv vc1:vc1 vidc: vividas: vivo:viv vmd: vobsub:idx voc: vpk:vpk ",
    "vplayer:txt vqf:vqf,vql,vqe vvc:h266,266,vvc w64: wady:way wav: wavarc:wa wc3movie: webp_anim: webp_pipe: ",
    "webvtt:vtt,webvtt wsaud: wsd:wsd wsvqa: wtv: wv: wve: xa: xbm_pipe: xmd:xmd xmv:xmv xpm_pipe: xvag:xvag ",
    "xwd_pipe: xwma: yop:yop yuv4mpegpipe:y4m ",
);

/// How many readers are asked about at once.
const AT_ONCE: usize = 8;

/// Each reader's name, as `-demuxers` lists it, and the endings it names.
pub type Readers = Vec<(String, Vec<String>)>;

/// The names in `ffmpeg -demuxers`: lines of the flag D and a name, which may be several with commas.
pub fn parse_demuxer_names(listing: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut body = false;
    for line in listing.lines() {
        let mut f = line.split_whitespace();
        let first = f.next().unwrap_or_default();
        if !first.is_empty() && first.bytes().all(|b| b == b'-') {
            body = true;
        } else if body
            && first.starts_with('D')
            && let Some(name) = f.next()
        {
            // FFmpeg 7.1 and later put a `d` between the two for a device.
            let name = if name == "d" { continue } else { name };
            set.insert(name.to_owned());
        }
    }
    set
}

/// The endings in `ffmpeg -h demuxer=NAME`.
pub fn parse_common_extensions(help: &str) -> Vec<String> {
    let Some(line) = help.lines().find_map(|l| l.trim().strip_prefix("Common extensions:")) else { return Vec::new() };
    line.trim().trim_end_matches('.').split(',').map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned).collect()
}

/// The endings of a reader named in [`KNOWN`]; empty when FFmpeg names none for it.
fn known_endings(name: &str) -> Option<Vec<String>> {
    let (_, endings) = KNOWN.split_whitespace().filter_map(|r| r.split_once(':')).find(|(n, _)| *n == name)?;
    Some(endings.split(',').filter(|e| !e.is_empty()).map(str::to_owned).collect())
}

impl Tools {
    async fn listed_readers(&self) -> Option<BTreeSet<String>> {
        let opts = RunOptions { timeout: Some(Duration::from_secs(30)), ..RunOptions::default() };
        let out = proc::run_checked(&self.ffmpeg, &proc::args(["-hide_banner", "-demuxers"]), &opts).await.ok()?;
        let names = parse_demuxer_names(&String::from_utf8_lossy(&out.stdout));
        (!names.is_empty()).then_some(names)
    }

    /// What tells one FFmpeg build from another: its version and the readers it has. `None` when it can't be asked.
    pub async fn build(&self) -> Option<String> {
        let version = self.version.as_deref()?;
        let names = self.listed_readers().await?.into_iter().collect::<Vec<_>>().join(" ");
        let digest = Sha256::digest(names.as_bytes());
        let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        Some(format!("{version} {hex}"))
    }

    /// The endings of each reader this FFmpeg has and a library file may be read with ([`LIBRARY_FORMATS`]).
    pub async fn reader_endings(&self) -> Option<Readers> {
        let allowed: BTreeSet<&str> = LIBRARY_FORMATS.split(',').collect();
        let names = self.listed_readers().await?;
        let mut all = Readers::new();
        let mut unknown = Vec::new();
        for name in names.into_iter().filter(|n| n.split(',').any(|p| allowed.contains(p))) {
            match known_endings(&name) {
                Some(endings) if endings.is_empty() => {}
                Some(endings) => all.push((name, endings)),
                None => unknown.push(name),
            }
        }
        let mut wanted = unknown.into_iter();
        let mut jobs = tokio::task::JoinSet::new();
        loop {
            while jobs.len() < AT_ONCE {
                let Some(name) = wanted.next() else { break };
                let ffmpeg = self.ffmpeg.clone();
                jobs.spawn(async move {
                    let first = name.split(',').next().unwrap_or_default();
                    let args = proc::args(["-hide_banner", "-h", &format!("demuxer={first}")]);
                    let opts = RunOptions { timeout: Some(Duration::from_secs(15)), ..RunOptions::default() };
                    let out = proc::run(&ffmpeg, &args, &opts).await.ok()?;
                    let endings = parse_common_extensions(&String::from_utf8_lossy(&out.stdout));
                    (!endings.is_empty()).then_some((name, endings))
                });
            }
            let Some(done) = jobs.join_next().await else { break };
            all.extend(done.ok().flatten());
        }
        all.sort();
        (!all.is_empty()).then_some(all)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_ffmpeg_says_is_read() {
        let list = "Demuxers:\n D. = Demuxing supported\n --\n D   aa   Audible AA\n D d lavfi  Libavfilter\n D  matroska,webm Matroska\n";
        let names: Vec<String> = parse_demuxer_names(list).into_iter().collect();
        assert_eq!(names, ["aa", "matroska,webm"]);
        let help = "Demuxer matroska,webm [Matroska / WebM]:\n    Common extensions: mkv,mk3d,mka,mks,webm.\n";
        assert_eq!(parse_common_extensions(help), ["mkv", "mk3d", "mka", "mks", "webm"]);
        assert!(parse_common_extensions("Demuxer x [X]:\n").is_empty());
    }

    #[test]
    fn the_endings_of_a_known_reader_need_no_asking() {
        assert_eq!(known_endings("matroska,webm").unwrap(), ["mkv", "mk3d", "mka", "mks", "webm"]);
        assert_eq!(known_endings("bfi").unwrap(), [""; 0]);
        assert!(known_endings("webm").is_none() && known_endings("a_new_one").is_none());
        // A reader a library file is never read with has no place in the list.
        let allowed: BTreeSet<&str> = LIBRARY_FORMATS.split(',').collect();
        for reader in KNOWN.split_whitespace() {
            let (names, _) = reader.split_once(':').unwrap();
            assert!(names.split(',').any(|n| allowed.contains(n)), "{names}");
        }
    }

    #[tokio::test]
    async fn this_build_names_the_endings_it_reads() {
        let Some(t) = crate::tools::testing::tools().await else { return };
        let readers = t.reader_endings().await.unwrap();
        assert!(readers.iter().any(|(n, e)| n.starts_with("matroska") && e.iter().any(|e| e == "mkv")), "{readers:?}");
        assert!(t.build().await.unwrap().starts_with("ffmpeg version "));
    }
}
