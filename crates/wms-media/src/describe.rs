// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Words and small facts about streams: the audio format name (LIB-015), languages, bit depth (LIB2-076) and the
//! stereo 3D hint a file's name can give (LIB2-077, detection).
//!
//! The filter that flattens a 3D picture to one eye ([`flatten_filter`], LIB2-077) lives here beside the detection,
//! so the packing and the filter that undoes it are read in one place. The picture range classes (LIB2-075) are
//! [`picture_range`] and [`dynamic_range_name`].

use crate::info::{Hdr, Stereo3d, StreamInfo};

/// The audio format of a stream as the library shows it: the codec and the channels, "E-AC-3 5.1", "AAC stereo",
/// "TrueHD Atmos 7.1". Empty when the stream has no codec.
pub fn audio_format_name(s: &StreamInfo) -> String {
    let (channels, objects) = s.audio.as_ref().map_or((0, false), |a| (a.channels, a.objects));
    audio_format_from(&s.codec, channels, objects)
}

/// As [`audio_format_name`], from a codec name and a channel count (a disc's title lists just those).
pub fn audio_format_from(codec: &str, channels: u32, objects: bool) -> String {
    let lower = codec.to_ascii_lowercase();
    let mut name = match lower.as_str() {
        "" => return String::new(),
        "ac3" => "AC-3".to_string(),
        "eac3" => "E-AC-3".to_string(),
        "truehd" => "TrueHD".to_string(),
        "mlp" => "MLP".to_string(),
        "dts" => "DTS".to_string(),
        "aac" | "aac_latm" => "AAC".to_string(),
        "mp3" | "mp3float" => "MP3".to_string(),
        "mp2" => "MP2".to_string(),
        "opus" => "Opus".to_string(),
        "vorbis" => "Vorbis".to_string(),
        "flac" => "FLAC".to_string(),
        "alac" => "ALAC".to_string(),
        c if c.starts_with("pcm_") => "PCM".to_string(),
        c => c.to_ascii_uppercase(),
    };
    if objects {
        name.push_str(" Atmos");
    }
    match channels {
        0 => name,
        1 => name + " mono",
        2 => name + " stereo",
        6 => name + " 5.1",
        8 => name + " 7.1",
        n => format!("{name} {n}ch"),
    }
}

/// ISO 639-2 terminology codes that differ from the bibliographic ones the library keeps (ISO 639-2/B).
const T_TO_B: &[(&str, &str)] = &[
    ("sqi", "alb"),
    ("hye", "arm"),
    ("eus", "baq"),
    ("mya", "bur"),
    ("zho", "chi"),
    ("ces", "cze"),
    ("nld", "dut"),
    ("fra", "fre"),
    ("kat", "geo"),
    ("deu", "ger"),
    ("ell", "gre"),
    ("isl", "ice"),
    ("mkd", "mac"),
    ("mri", "mao"),
    ("msa", "may"),
    ("fas", "per"),
    ("ron", "rum"),
    ("slk", "slo"),
    ("bod", "tib"),
    ("cym", "wel"),
];

/// Every ISO 639-1 language with its other codes (ISO 639-2 in both forms, a few retired two-letter ones) and its
/// English name, plus the three-letter codes media often carries that have no two-letter one. The same table the Go
/// server's language reader used. The first field is the shortest code and is what readers normalise to.
const LANGUAGES: &[(&str, &[&str], &str)] = &[
    ("aa", &["aar"], "Afar"),
    ("ab", &["abk"], "Abkhazian"),
    ("ae", &["ave"], "Avestan"),
    ("af", &["afr"], "Afrikaans"),
    ("ak", &["aka"], "Akan"),
    ("am", &["amh"], "Amharic"),
    ("an", &["arg"], "Aragonese"),
    ("ar", &["ara"], "Arabic"),
    ("as", &["asm"], "Assamese"),
    ("av", &["ava"], "Avaric"),
    ("ay", &["aym"], "Aymara"),
    ("az", &["aze"], "Azerbaijani"),
    ("ba", &["bak"], "Bashkir"),
    ("be", &["bel"], "Belarusian"),
    ("bg", &["bul"], "Bulgarian"),
    ("bh", &["bih"], "Bihari"),
    ("bi", &["bis"], "Bislama"),
    ("bm", &["bam"], "Bambara"),
    ("bn", &["ben"], "Bangla"),
    ("bo", &["bod", "tib"], "Tibetan"),
    ("br", &["bre"], "Breton"),
    ("bs", &["bos"], "Bosnian"),
    ("ca", &["cat"], "Catalan"),
    ("ce", &["che"], "Chechen"),
    ("ch", &["cha"], "Chamorro"),
    ("co", &["cos"], "Corsican"),
    ("cr", &["cre"], "Cree"),
    ("cs", &["ces", "cze"], "Czech"),
    ("cu", &["chu"], "Church Slavic"),
    ("cv", &["chv"], "Chuvash"),
    ("cy", &["cym", "wel"], "Welsh"),
    ("da", &["dan"], "Danish"),
    ("de", &["deu", "ger"], "German"),
    ("dv", &["div"], "Divehi"),
    ("dz", &["dzo"], "Dzongkha"),
    ("ee", &["ewe"], "Ewe"),
    ("el", &["ell", "gre"], "Greek"),
    ("en", &["eng"], "English"),
    ("eo", &["epo"], "Esperanto"),
    ("es", &["spa"], "Spanish"),
    ("et", &["est"], "Estonian"),
    ("eu", &["eus", "baq"], "Basque"),
    ("fa", &["fas", "per"], "Persian"),
    ("ff", &["ful"], "Fula"),
    ("fi", &["fin"], "Finnish"),
    ("fj", &["fij"], "Fijian"),
    ("fo", &["fao"], "Faroese"),
    ("fr", &["fra", "fre"], "French"),
    ("fy", &["fry"], "Western Frisian"),
    ("ga", &["gle"], "Irish"),
    ("gd", &["gla"], "Scottish Gaelic"),
    ("gl", &["glg"], "Galician"),
    ("gn", &["grn"], "Guarani"),
    ("gu", &["guj"], "Gujarati"),
    ("gv", &["glv"], "Manx"),
    ("ha", &["hau"], "Hausa"),
    ("he", &["heb", "iw"], "Hebrew"),
    ("hi", &["hin"], "Hindi"),
    ("ho", &["hmo"], "Hiri Motu"),
    ("hr", &["hrv"], "Croatian"),
    ("ht", &["hat"], "Haitian Creole"),
    ("hu", &["hun"], "Hungarian"),
    ("hy", &["hye", "arm"], "Armenian"),
    ("hz", &["her"], "Herero"),
    ("ia", &["ina"], "Interlingua"),
    ("id", &["ind", "in"], "Indonesian"),
    ("ie", &["ile"], "Interlingue"),
    ("ig", &["ibo"], "Igbo"),
    ("ii", &["iii"], "Sichuan Yi"),
    ("ik", &["ipk"], "Inupiaq"),
    ("io", &["ido"], "Ido"),
    ("is", &["isl", "ice"], "Icelandic"),
    ("it", &["ita"], "Italian"),
    ("iu", &["iku"], "Inuktitut"),
    ("ja", &["jpn"], "Japanese"),
    ("jv", &["jav"], "Javanese"),
    ("ka", &["kat", "geo"], "Georgian"),
    ("kg", &["kon"], "Kongo"),
    ("ki", &["kik"], "Kikuyu"),
    ("kj", &["kua"], "Kuanyama"),
    ("kk", &["kaz"], "Kazakh"),
    ("kl", &["kal"], "Kalaallisut"),
    ("km", &["khm"], "Khmer"),
    ("kn", &["kan"], "Kannada"),
    ("ko", &["kor"], "Korean"),
    ("kr", &["kau"], "Kanuri"),
    ("ks", &["kas"], "Kashmiri"),
    ("ku", &["kur"], "Kurdish"),
    ("kv", &["kom"], "Komi"),
    ("kw", &["cor"], "Cornish"),
    ("ky", &["kir"], "Kyrgyz"),
    ("la", &["lat"], "Latin"),
    ("lb", &["ltz"], "Luxembourgish"),
    ("lg", &["lug"], "Ganda"),
    ("li", &["lim"], "Limburgish"),
    ("ln", &["lin"], "Lingala"),
    ("lo", &["lao"], "Lao"),
    ("lt", &["lit"], "Lithuanian"),
    ("lu", &["lub"], "Luba-Katanga"),
    ("lv", &["lav"], "Latvian"),
    ("mg", &["mlg"], "Malagasy"),
    ("mh", &["mah"], "Marshallese"),
    ("mi", &["mri", "mao"], "Māori"),
    ("mk", &["mkd", "mac"], "Macedonian"),
    ("ml", &["mal"], "Malayalam"),
    ("mn", &["mon"], "Mongolian"),
    ("mr", &["mar"], "Marathi"),
    ("ms", &["msa", "may"], "Malay"),
    ("mt", &["mlt"], "Maltese"),
    ("my", &["mya", "bur"], "Burmese"),
    ("na", &["nau"], "Nauru"),
    ("nb", &["nob"], "Norwegian Bokmål"),
    ("nd", &["nde"], "North Ndebele"),
    ("ne", &["nep"], "Nepali"),
    ("ng", &["ndo"], "Ndonga"),
    ("nl", &["nld", "dut"], "Dutch"),
    ("nn", &["nno"], "Norwegian Nynorsk"),
    ("no", &["nor"], "Norwegian"),
    ("nr", &["nbl"], "South Ndebele"),
    ("nv", &["nav"], "Navajo"),
    ("ny", &["nya"], "Nyanja"),
    ("oc", &["oci"], "Occitan"),
    ("oj", &["oji"], "Ojibwa"),
    ("om", &["orm"], "Oromo"),
    ("or", &["ori"], "Odia"),
    ("os", &["oss"], "Ossetic"),
    ("pa", &["pan"], "Punjabi"),
    ("pi", &["pli"], "Pali"),
    ("pl", &["pol"], "Polish"),
    ("ps", &["pus"], "Pashto"),
    ("pt", &["por"], "Portuguese"),
    ("qu", &["que"], "Quechua"),
    ("rm", &["roh"], "Romansh"),
    ("rn", &["run"], "Rundi"),
    ("ro", &["ron", "rum", "mo", "mol"], "Romanian"),
    ("ru", &["rus"], "Russian"),
    ("rw", &["kin"], "Kinyarwanda"),
    ("sa", &["san"], "Sanskrit"),
    ("sc", &["srd"], "Sardinian"),
    ("sd", &["snd"], "Sindhi"),
    ("se", &["sme"], "Northern Sami"),
    ("sg", &["sag"], "Sango"),
    ("si", &["sin"], "Sinhala"),
    ("sk", &["slk", "slo"], "Slovak"),
    ("sl", &["slv"], "Slovenian"),
    ("sm", &["smo"], "Samoan"),
    ("sn", &["sna"], "Shona"),
    ("so", &["som"], "Somali"),
    ("sq", &["sqi", "alb"], "Albanian"),
    ("sr", &["srp"], "Serbian"),
    ("ss", &["ssw"], "Swati"),
    ("st", &["sot"], "Southern Sotho"),
    ("su", &["sun"], "Sundanese"),
    ("sv", &["swe"], "Swedish"),
    ("sw", &["swa"], "Swahili"),
    ("ta", &["tam"], "Tamil"),
    ("te", &["tel"], "Telugu"),
    ("tg", &["tgk"], "Tajik"),
    ("th", &["tha"], "Thai"),
    ("ti", &["tir"], "Tigrinya"),
    ("tk", &["tuk"], "Turkmen"),
    ("tl", &["tgl"], "Tagalog"),
    ("tn", &["tsn"], "Tswana"),
    ("to", &["ton"], "Tongan"),
    ("tr", &["tur"], "Turkish"),
    ("ts", &["tso"], "Tsonga"),
    ("tt", &["tat"], "Tatar"),
    ("tw", &["twi"], "Twi"),
    ("ty", &["tah"], "Tahitian"),
    ("ug", &["uig"], "Uyghur"),
    ("uk", &["ukr"], "Ukrainian"),
    ("ur", &["urd"], "Urdu"),
    ("uz", &["uzb"], "Uzbek"),
    ("ve", &["ven"], "Venda"),
    ("vi", &["vie"], "Vietnamese"),
    ("vo", &["vol"], "Volapük"),
    ("wa", &["wln"], "Walloon"),
    ("wo", &["wol"], "Wolof"),
    ("xh", &["xho"], "Xhosa"),
    ("yi", &["yid", "ji"], "Yiddish"),
    ("yo", &["yor"], "Yoruba"),
    ("za", &["zha"], "Zhuang"),
    ("zh", &["zho", "chi"], "Chinese"),
    ("zu", &["zul"], "Zulu"),
    ("ast", &[], "Asturian"),
    ("ceb", &[], "Cebuano"),
    ("cmn", &[], "Mandarin Chinese"),
    ("fil", &[], "Filipino"),
    ("gsw", &[], "Swiss German"),
    ("haw", &[], "Hawaiian"),
    ("hmn", &[], "Hmong"),
    ("kab", &[], "Kabyle"),
    ("mni", &[], "Manipuri"),
    ("nan", &[], "Min Nan Chinese"),
    ("nds", &[], "Low German"),
    ("sco", &[], "Scots"),
    ("tlh", &[], "Klingon"),
    ("yue", &[], "Cantonese"),
    ("wuu", &[], "Wu Chinese"),
    ("mul", &[], "Multiple languages"),
    ("zxx", &[], "No language"),
    ("und", &[], "Undetermined"),
    ("mis", &[], "Uncoded language"),
];

fn language_entry(code: &str) -> Option<&'static (&'static str, &'static [&'static str], &'static str)> {
    let c = code.trim().to_ascii_lowercase();
    LANGUAGES.iter().find(|(short, others, _)| *short == c || others.contains(&c.as_str()))
}

/// The language a tag stands for, as its shortest code: "pt-BR", "por" and "pt" are "pt"; "ger" and "deu" are "de";
/// "kat" is "ka". None when the language is not in the table (a well-formed rare code is not refused, it just has no
/// short form; use [`normalize_language`] for that).
pub fn language_base(tag: &str) -> Option<&'static str> {
    let base = tag.trim().split(['-', '_']).next().unwrap_or("");
    language_entry(base).map(|(short, ..)| *short)
}

/// A language's English name from any form of its tag ("Georgian" for "kat"); None when unknown.
pub fn language_name(tag: &str) -> Option<&'static str> {
    let base = tag.trim().split(['-', '_']).next().unwrap_or("");
    language_entry(base).map(|(.., name)| *name)
}

/// The shortest code of a language given by its English name, in any case ("dutch" is "nl"); None when unknown.
pub fn language_from_name(name: &str) -> Option<&'static str> {
    let n = name.trim();
    LANGUAGES.iter().find(|(.., english)| english.eq_ignore_ascii_case(n)).map(|(short, ..)| *short)
}

/// A language tag as the library keeps it: lower case, ISO 639-2/B when it's a three-letter code. "und", "zxx",
/// "mis" and "" are no language (None). Longer tags (BCP 47, "pt-BR") are kept, lower-cased in the language part.
pub fn normalize_language(tag: &str) -> Option<String> {
    let t = tag.trim().trim_matches('\0');
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if matches!(lower.as_str(), "und" | "zxx" | "mis" | "mul") {
        return None;
    }
    if lower.len() == 3 {
        return Some(T_TO_B.iter().find(|(t, _)| *t == lower).map_or(lower.clone(), |(_, b)| (*b).to_string()));
    }
    Some(lower)
}

/// Bits per colour sample from a pixel format name, 8 when it doesn't say more: "yuv420p10le" is 10, "p010le" is
/// 10, "nv12" and "rgb24" are 8.
pub fn bit_depth_from_pixel_format(pix_fmt: &str) -> u8 {
    let f = pix_fmt.trim();
    for (prefix, depth) in [("p010", 10), ("p012", 12), ("p016", 16), ("nv", 8)] {
        if f.starts_with(prefix) {
            return depth;
        }
    }
    let f = f.trim_end_matches("le").trim_end_matches("be");
    let digits: String =
        f.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    match digits.parse::<u32>() {
        Ok(9) => 9,
        Ok(10) => 10,
        Ok(12) => 12,
        Ok(14) => 14,
        Ok(16) | Ok(48) | Ok(64) => 16,
        _ => 8,
    }
}

/// Whether a field order from FFmpeg means the fields are stored one after the other.
pub fn is_interlaced(field_order: &str) -> bool {
    matches!(field_order, "tt" | "bb" | "tb" | "bt")
}

/// A 3D picture stored in one frame, from what the file says (a Matroska stereo mode or ffprobe's "Stereo 3D" type).
pub fn stereo_from_mode(mode: &str) -> Option<Stereo3d> {
    let m = mode.to_ascii_lowercase();
    if m == "left_right" || m == "right_left" {
        return Some(Stereo3d::SideBySide);
    }
    if m.contains("multiview") || m.contains("mvc") || m.contains("multi-view") {
        Some(Stereo3d::MultiView)
    } else if m.contains("side") && !m.contains("mono") {
        Some(Stereo3d::SideBySide)
    } else if m.contains("top") || m.contains("bottom") {
        Some(Stereo3d::TopBottom)
    } else {
        None
    }
}

/// A 3D picture from the way such files are named: "Film.3D.HSBS.mkv", "Film (half-sbs).mkv", "Film.TAB.mkv".
pub fn stereo_from_file_name(file_name: &str) -> Option<Stereo3d> {
    let lower = file_name.to_ascii_lowercase();
    let mut result = None;
    for token in lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()) {
        let t = token.strip_prefix("3d").filter(|r| !r.is_empty()).unwrap_or(token);
        let t = t.strip_prefix("half").unwrap_or(t);
        let t = t.strip_prefix('h').filter(|r| matches!(*r, "sbs" | "tab" | "ou")).unwrap_or(t);
        match t {
            "sbs" => return Some(Stereo3d::SideBySide),
            "tab" | "ou" => result = result.or(Some(Stereo3d::TopBottom)),
            _ => {}
        }
    }
    result
}

/// The class of a picture's range (LIB2-075). Dolby Vision with a base layer other players can show counts as that base
/// layer; profile 5 has none (its colours come out wrong without a Dolby Vision decoder).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureRange {
    /// An ordinary picture.
    Sdr,
    /// Perceptual quantiser (SMPTE ST 2084).
    Hdr10,
    /// Hybrid log-gamma.
    Hlg,
    /// Dolby Vision profile 5.
    Dv5,
}

impl PictureRange {
    /// The word the library stores and shows: `sdr`, `hdr10`, `hlg`, `dv5`.
    pub fn as_str(self) -> &'static str {
        match self {
            PictureRange::Sdr => "sdr",
            PictureRange::Hdr10 => "hdr10",
            PictureRange::Hlg => "hlg",
            PictureRange::Dv5 => "dv5",
        }
    }

    /// Whether it is anything but an ordinary picture.
    pub fn is_hdr(self) -> bool {
        self != PictureRange::Sdr
    }
}

/// Classes a picture stream: profile 5 is `dv5`; a Dolby Vision base layer of 1 or 6 is `hdr10`, 2 is `sdr`, 4 is `hlg`;
/// otherwise the colour transfer decides (`smpte2084` is `hdr10`, `arib-std-b67` is `hlg`). Anything else, and a stream
/// with no picture facts, is `sdr`.
pub fn picture_range(s: &StreamInfo) -> PictureRange {
    let Some(v) = s.video.as_ref() else { return PictureRange::Sdr };
    if let Some((profile, compat)) = v.dolby_vision {
        if profile == 5 {
            return PictureRange::Dv5;
        }
        match compat {
            1 | 6 => return PictureRange::Hdr10,
            2 => return PictureRange::Sdr,
            4 => return PictureRange::Hlg,
            _ => {}
        }
    }
    match v.color_transfer.as_deref() {
        Some("smpte2084") => PictureRange::Hdr10,
        Some("arib-std-b67") => PictureRange::Hlg,
        _ => PictureRange::Sdr,
    }
}

/// What the range class alone doesn't say: "Dolby Vision profile 8.1" or "HDR10+". Dolby Vision wins when both are there.
pub fn dynamic_range_name(s: &StreamInfo) -> Option<String> {
    let v = s.video.as_ref()?;
    if let Some((profile, compat)) = v.dolby_vision {
        return Some(format!("Dolby Vision profile {profile}.{compat}"));
    }
    v.hdr.contains(&Hdr::Hdr10Plus).then(|| "HDR10+".to_string())
}

/// The filter that keeps the left eye of a 3D picture stored in one frame (LIB2-077). A half-width pair is stretched
/// back to its proper shape; a full-width one is simply cut in two. `None` for a picture that is not packed in one
/// frame (a multi-view picture keeps its second eye elsewhere, and a filter can't reach it).
pub fn flatten_filter(mode: Stereo3d, width: u32, height: u32) -> Option<&'static str> {
    let ratio = if height > 0 { f64::from(width) / f64::from(height) } else { 0.0 };
    let wide = height > 0 && ratio >= 2.8;
    let tall = height > 0 && ratio <= 1.1;
    match mode {
        Stereo3d::SideBySide if wide => Some("crop=iw/2:ih:0:0"),
        Stereo3d::SideBySide => Some("crop=iw/2:ih:0:0,scale=iw*2:ih,setsar=1"),
        Stereo3d::TopBottom if tall => Some("crop=iw:ih/2:0:0"),
        Stereo3d::TopBottom => Some("crop=iw:ih/2:0:0,scale=iw:ih*2,setsar=1"),
        Stereo3d::MultiView => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::info::{AudioFacts, StreamKind};

    fn audio(codec: &str, channels: u32, objects: bool) -> StreamInfo {
        StreamInfo {
            index: 0,
            kind: StreamKind::Audio,
            codec: codec.into(),
            codec_tag: String::new(),
            profile: None,
            level: None,
            bitrate: None,
            language: None,
            title: None,
            default: false,
            forced: false,
            accessibility: false,
            hearing_impaired: false,
            commentary: false,
            video: None,
            audio: Some(AudioFacts { channels, objects, ..AudioFacts::default() }),
            filename: None,
        }
    }

    #[test]
    fn audio_format_names() {
        assert_eq!(audio_format_name(&audio("eac3", 6, false)), "E-AC-3 5.1");
        assert_eq!(audio_format_name(&audio("ac3", 6, false)), "AC-3 5.1");
        assert_eq!(audio_format_name(&audio("truehd", 8, true)), "TrueHD Atmos 7.1");
        assert_eq!(audio_format_name(&audio("aac", 2, false)), "AAC stereo");
        assert_eq!(audio_format_name(&audio("flac", 1, false)), "FLAC mono");
        assert_eq!(audio_format_name(&audio("pcm_s24le", 2, false)), "PCM stereo");
        assert_eq!(audio_format_name(&audio("dts", 7, false)), "DTS 7ch");
        assert_eq!(audio_format_name(&audio("opus", 0, false)), "Opus");
        assert_eq!(audio_format_name(&audio("", 2, false)), "");
        assert_eq!(audio_format_from("PCM_BLURAY", 6, false), "PCM 5.1");
    }

    #[test]
    fn languages() {
        assert_eq!(normalize_language("fra").as_deref(), Some("fre"));
        assert_eq!(normalize_language("ENG").as_deref(), Some("eng"));
        assert_eq!(normalize_language("und"), None);
        assert_eq!(normalize_language(""), None);
        assert_eq!(normalize_language("pt-BR").as_deref(), Some("pt-br"));
    }

    #[test]
    fn language_table() {
        assert_eq!(language_base("kat"), Some("ka"));
        assert_eq!(language_base("geo"), Some("ka"));
        assert_eq!(language_base("pt-BR"), Some("pt"));
        assert_eq!(language_base("deu"), Some("de"));
        assert_eq!(language_base("fil"), Some("fil"));
        assert_eq!(language_base("xx"), None);
        assert_eq!(language_name("kat"), Some("Georgian"));
        assert_eq!(language_from_name("GEORGIAN"), Some("ka"));
        assert_eq!(language_from_name("nonsense"), None);
    }

    #[test]
    fn bit_depths() {
        for (f, d) in [
            ("yuv420p", 8),
            ("yuv420p10le", 10),
            ("yuv444p12be", 12),
            ("p010le", 10),
            ("nv12", 8),
            ("rgb24", 8),
            ("gray16le", 16),
            ("yuva420p10le", 10),
            ("pal8", 8),
        ] {
            assert_eq!(bit_depth_from_pixel_format(f), d, "{f}");
        }
        assert!(
            is_interlaced("tt") && is_interlaced("bt") && !is_interlaced("progressive") && !is_interlaced("unknown")
        );
    }

    #[test]
    fn stereo_modes_and_names() {
        assert_eq!(stereo_from_mode("side by side (left eye first)"), Some(Stereo3d::SideBySide));
        assert_eq!(stereo_from_mode("top and bottom"), Some(Stereo3d::TopBottom));
        assert_eq!(stereo_from_mode("mono"), None);
        assert_eq!(stereo_from_mode("2D"), None);
        for (name, want) in [
            ("Film.3D.HSBS.mkv", Some(Stereo3d::SideBySide)),
            ("Film (half-sbs).mkv", Some(Stereo3d::SideBySide)),
            ("Film.SBS.mkv", Some(Stereo3d::SideBySide)),
            ("Film 3D-SBS.mp4", Some(Stereo3d::SideBySide)),
            ("Film.TAB.mkv", Some(Stereo3d::TopBottom)),
            ("Film [H-OU].mkv", Some(Stereo3d::TopBottom)),
            ("Film.HalfOU.mkv", Some(Stereo3d::TopBottom)),
            ("Absolutely tabletop.mkv", None),
            ("Film.mkv", None),
        ] {
            assert_eq!(stereo_from_file_name(name), want, "{name}");
        }
    }

    fn video(f: impl FnOnce(&mut crate::info::VideoFacts)) -> StreamInfo {
        let mut s = audio("hevc", 0, false);
        s.kind = StreamKind::Video;
        let mut v = crate::info::VideoFacts::default();
        f(&mut v);
        s.video = Some(v);
        s
    }

    /// LIB2-075.
    #[test]
    fn picture_range_classes() {
        assert_eq!(picture_range(&video(|_| {})), PictureRange::Sdr);
        assert_eq!(picture_range(&video(|v| v.color_transfer = Some("smpte2084".into()))), PictureRange::Hdr10);
        assert_eq!(picture_range(&video(|v| v.color_transfer = Some("arib-std-b67".into()))), PictureRange::Hlg);
        // Dolby Vision: profile 5 has no base layer; the base layer's kind comes from the record.
        let dv = |p, c, t: Option<&str>| {
            video(move |v| {
                v.dolby_vision = Some((p, c));
                v.color_transfer = t.map(str::to_string);
            })
        };
        assert_eq!(picture_range(&dv(5, 0, Some("smpte2084"))), PictureRange::Dv5);
        assert_eq!(picture_range(&dv(8, 1, None)), PictureRange::Hdr10);
        assert_eq!(picture_range(&dv(7, 6, None)), PictureRange::Hdr10);
        assert_eq!(picture_range(&dv(8, 2, Some("smpte2084"))), PictureRange::Sdr);
        assert_eq!(picture_range(&dv(8, 4, None)), PictureRange::Hlg);
        // A record that says nothing about the base layer leaves it to the transfer.
        assert_eq!(picture_range(&dv(10, 0, Some("smpte2084"))), PictureRange::Hdr10);
        assert_eq!(picture_range(&audio("aac", 2, false)), PictureRange::Sdr);
        assert_eq!(PictureRange::Dv5.as_str(), "dv5");
        assert!(PictureRange::Hlg.is_hdr() && !PictureRange::Sdr.is_hdr());
        // What the class doesn't say.
        let plus = video(|v| v.hdr = vec![Hdr::Hdr10, Hdr::Hdr10Plus]);
        assert_eq!(dynamic_range_name(&plus).as_deref(), Some("HDR10+"));
        assert_eq!(dynamic_range_name(&dv(8, 1, None)).as_deref(), Some("Dolby Vision profile 8.1"));
        assert_eq!(dynamic_range_name(&video(|_| {})), None);
    }

    /// LIB2-077, the flattening half.
    #[test]
    fn flattening_keeps_the_left_eye() {
        assert_eq!(flatten_filter(Stereo3d::SideBySide, 3840, 1080), Some("crop=iw/2:ih:0:0"));
        assert_eq!(flatten_filter(Stereo3d::SideBySide, 1920, 1080), Some("crop=iw/2:ih:0:0,scale=iw*2:ih,setsar=1"));
        assert_eq!(flatten_filter(Stereo3d::TopBottom, 1920, 2160), Some("crop=iw:ih/2:0:0"));
        assert_eq!(flatten_filter(Stereo3d::TopBottom, 1920, 1080), Some("crop=iw:ih/2:0:0,scale=iw:ih*2,setsar=1"));
        assert_eq!(flatten_filter(Stereo3d::MultiView, 1920, 1080), None);
    }
}
