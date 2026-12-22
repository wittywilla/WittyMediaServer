// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which formats FFmpeg may open (LIB2-079).
//!
//! FFmpeg picks how to read a file from what the file looks like, whatever it is called, and some of what it can
//! pick reads other files: a "film" whose bytes are FFmpeg's list format reads what the list names, and a text file
//! becomes pictures of its words. Whitelisting protocols doesn't help, as these open plain files. So a file from a
//! library is only ever read as a format on this list, of containers, sound and pictures.
//!
//! The list comes from every demuxer in the FFmpeg builds the project ships and the one common on Linux, less those
//! that follow addresses or read text: concat, hls, dash, imf, sdp, rtp, rtsp, sap, webm_dash_manifest, ffmetadata,
//! tty, bin, xbin, adf, idf, data, the svg reader, the script hosts, dvdvideo, lavfi and capture devices. Raw formats
//! are left out as no file can be recognised as one. FFmpeg looks through everything it knows and only then checks
//! the list, so a file that looks most like something else is refused, which is the point.

use std::ffi::OsString;
use std::path::Path;

/// The formats a library file may be read as, comma separated, as `-format_whitelist` wants them.
pub const LIBRARY_FORMATS: &str = concat!(
    "3dostr,4xm,aa,aac,aax,ac3,ac4,ace,acm,act,adp,ads,adx,aea,afc,aiff,aix,alias_pix,alp,amr,amrnb,amrwb,anm,apac,",
    "apc,ape,apm,apng,aptx,aptx_hd,apv,aqtitle,argo_asf,argo_brp,argo_cvg,asf,asf_o,ass,ast,astc,au,av1,avi,avr,",
    "avs,avs2,avs3,bethsoftvid,bfi,bfstm,bink,binka,bit,bmp_pipe,bmv,boa,bonk,brender_pix,brstm,c93,caf,cavsvideo,",
    "cdg,cdxl,cine,codec2,codec2raw,cri_pipe,daud,dcstr,dds_pipe,derf,dfa,dfpwm,dhav,dirac,dnxhd,dpx_pipe,dsf,",
    "dsicin,dss,dts,dtshd,dv,dvbsub,dvbtxt,dxa,ea,ea_cdata,eac3,epaf,evc,exr_pipe,film_cpk,filmstrip,fits,flac,",
    "flic,flv,frm,fsb,fwse,g722,g723_1,g726,g726le,g728,g729,gdv,gem_pipe,genh,gif,gif_pipe,gsm,gxf,h261,h263,h264,",
    "hca,hcom,hdr_pipe,hevc,hnm,hxvs,iamf,ico,idcin,iff,ifv,ilbc,ingenient,ipmovie,ipu,ircam,iss,iv8,ivf,ivr,",
    "j2k_pipe,jacosub,jpeg_mpf,jpeg_pipe,jpegls_pipe,jpegxl_anim,jpegxl_pipe,jpegxs_pipe,jv,ktx,kux,kvag,laf,lc3,",
    "libgme,libopenmpt,live_flv,lmlm4,loas,lrc,luodat,lvf,lxf,m4v,matroska,webm,mca,mcc,mgsts,microdvd,mjpeg,",
    "mjpeg_2000,mlp,mlv,mm,mmf,mods,moflex,mov,mp4,m4a,3gp,3g2,mj2,mp3,mpc,mpc8,mpeg,mpegts,mpegtsraw,mpegvideo,",
    "mpjpeg,mpl2,mpsub,msf,msnwctcp,msp,mtaf,mtv,musx,mv,mvi,mvr,mxf,mxg,nc,nistsphere,nsp,nsv,nut,nuv,obu,ogg,oma,",
    "osq,paf,pam_pipe,pbm_pipe,pcx_pipe,pdv,pfm_pipe,pgm_pipe,pgmyuv_pipe,pgx_pipe,phm_pipe,photocd_pipe,",
    "pictor_pipe,pjs,pmp,png_pipe,pp_bnk,ppm_pipe,psd_pipe,psxstr,pva,pvf,qcp,qdraw_pipe,qoa,qoi_pipe,r3d,rcwt,",
    "realtext,redspark,rka,rl2,rm,roq,rpl,rsd,rso,rw2_pipe,s337m,sami,sbc,sbg,scc,scd,sdns,sdr2,sds,sdx,ser,sga,",
    "sgi_pipe,shn,siff,simbiosis_imx,sln,smjpeg,smk,smush,sol,sox,spdif,srt,stl,subviewer,subviewer1,sunrast_pipe,",
    "sup,svag,svs,swf,tak,tedcaptions,thp,tiertexseq,tiff_pipe,tmv,truehd,tta,txd,ty,usm,vag,vbn_pipe,vc1,vc1test,",
    "vidc,vividas,vivo,vmd,vobsub,voc,vpk,vplayer,vqf,vvc,w64,wady,wav,wavarc,wc3movie,webp_anim,webp_pipe,webvtt,",
    "wsaud,wsd,wsvqa,wtv,wv,wve,xa,xbm_pipe,xmd,xmv,xpm_pipe,xvag,xwd_pipe,xwma,yop,yuv4mpegpipe",
);

/// Characters that make the image reader take a file's name as a pattern of many files.
const PATTERN_CHARS: &[char] = &['%', '*', '?', '{', '['];

/// What a disc's lists hold: program streams on a DVD, transport streams on a Blu-ray.
pub const DISC_FORMATS: &str = "concat,mpeg,mpegvideo,mpegts,mpegtsraw";

/// The list for one file: image2 is how FFmpeg reads most pictures, and is only safe for a name that can't be taken
/// for a pattern.
pub fn library_formats_for(path: &Path) -> String {
    if has_pattern_chars(path) { LIBRARY_FORMATS.to_string() } else { format!("{LIBRARY_FORMATS},image2") }
}

fn has_pattern_chars(path: &Path) -> bool {
    path.to_string_lossy().contains(PATTERN_CHARS)
}

/// Whether a file with such a name is a picture of a kind image2 reads, so it is told to read that one file.
fn literal_picture(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "jpe" | "png" | "bmp" | "tif" | "tiff" | "webp" | "gif" | "jxl" | "tga" | "jp2"
    ) && has_pattern_chars(path)
}

fn os(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

/// The input arguments that open a library file: only local file reading, and only as a real media format. A
/// downloaded "video" that is really a playlist must not make the server fetch addresses, or read other files.
pub fn file_input(path: &Path) -> Vec<OsString> {
    let mut args = if literal_picture(path) {
        os(&[
            "-format_whitelist",
            "image2",
            "-f",
            "image2",
            "-pattern_type",
            "none",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
    } else {
        let mut a = os(&["-format_whitelist"]);
        a.push(library_formats_for(path).into());
        a.extend(os(&["-protocol_whitelist", "file,pipe", "-i"]));
        a
    };
    args.push(path.as_os_str().to_owned());
    args
}

/// The input arguments for an ffconcat list of the parts of one library file, such as a film stored in two. The list is
/// written by the server from files the library holds, and what it names is read only as a library format.
pub fn parts_input(list: &Path) -> Vec<OsString> {
    let formats = format!("concat,{LIBRARY_FORMATS}");
    let mut a = os(&["-f", "concat", "-safe", "0", "-format_whitelist"]);
    a.push(formats.into());
    a.extend(os(&["-protocol_whitelist", "file,concat", "-i"]));
    a.push(list.to_string_lossy().replace('\\', "/").into());
    a
}

/// The input arguments for an ffconcat list of a disc's subfiles.
pub fn concat_input(list: &Path) -> Vec<OsString> {
    let mut a = os(&[
        "-f",
        "concat",
        "-safe",
        "0",
        "-format_whitelist",
        DISC_FORMATS,
        "-protocol_whitelist",
        "file,subfile,concat,concatf",
        "-probesize",
        "50M",
        "-analyzeduration",
        "20M",
        "-i",
    ]);
    a.push(list.to_string_lossy().replace('\\', "/").into());
    a
}

/// The input arguments for an ffconcat list the server wrote of addresses of its own on this computer: a disc stream
/// whose bytes a module hands over.
pub fn served_input(list: &Path) -> Vec<OsString> {
    let mut args = concat_input(list);
    for a in &mut args {
        if a == "file,subfile,concat,concatf" {
            *a = "file,concat,http,tcp".into();
        }
    }
    args
}

/// Takes the list out of what FFmpeg says about a file that isn't on it.
pub fn short_formats(stderr: &str) -> String {
    stderr.replace(LIBRARY_FORMATS, "(media formats)")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::redact_args;

    /// What follows addresses, or turns text into pictures, can't come back to the list by accident.
    #[test]
    fn library_formats_leave_out() {
        let list: Vec<&str> = LIBRARY_FORMATS.split(',').chain(["image2"]).collect();
        for bad in [
            "concat",
            "hls",
            "dash",
            "imf",
            "sdp",
            "rtp",
            "rtsp",
            "sap",
            "lavfi",
            "tty",
            "bin",
            "xbin",
            "adf",
            "idf",
            "data",
            "ffmetadata",
            "webm_dash_manifest",
            "avisynth",
            "vapoursynth",
            "dvdvideo",
            "svg_pipe",
            "image2pipe",
        ] {
            assert!(!list.contains(&bad), "{bad} is on the list");
        }
        for need in [
            "matroska",
            "webm",
            "mov",
            "mp4",
            "mpegts",
            "mpeg",
            "avi",
            "asf",
            "flv",
            "ogg",
            "mp3",
            "flac",
            "wav",
            "aac",
            "jpeg_pipe",
            "png_pipe",
            "webp_pipe",
            "gif",
            "image2",
        ] {
            assert!(list.contains(&need), "{need} isn't on the list");
        }
    }

    #[test]
    fn a_pattern_name_is_that_one_file() {
        for p in ["/a/b%d.jpg", "/a/b*.jpg", "/a/b?.jpg", "/a/{b}.jpg", "/a/[b].jpg", "/a%03d/b.jpg"] {
            assert!(!library_formats_for(Path::new(p)).contains("image2"), "{p} can be read as a pattern");
            let input = redact_args(&file_input(Path::new(p)));
            assert!(input.contains("-pattern_type none"), "{p}: {input}");
        }
        let odd_folder = redact_args(&file_input(Path::new("/a%d/b.mkv")));
        assert!(!odd_folder.contains("pattern_type") && !odd_folder.contains("image2"), "{odd_folder}");
        assert!(library_formats_for(Path::new("/a/b.jpg")).contains("image2"));
    }

    #[test]
    fn disc_input_has_a_whitelist() {
        let input = redact_args(&concat_input(Path::new("/x/list.ffconcat")));
        assert!(input.contains(&format!("-format_whitelist {DISC_FORMATS}")), "{input}");
    }

    #[test]
    fn logs_dont_hold_the_list() {
        let got = redact_args(&file_input(Path::new("/a/b.mkv")));
        assert!(!got.contains("matroska") && got.contains("(media formats)") && got.contains("/a/b.mkv"), "{got}");
    }

    #[test]
    fn the_list_is_cut_out_of_messages() {
        let msg = format!("x {LIBRARY_FORMATS} y");
        assert_eq!(short_formats(&msg), "x (media formats) y");
    }
}
