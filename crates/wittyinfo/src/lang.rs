// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Language tags in every form media carries them: ISO 639-1, 639-2 (both forms), 639-3 and BCP 47 with a script or
//! region. A well formed code this doesn't know is kept: a tag is never refused for being rare.

/// Every ISO 639-1 code, each with its other codes.
const TABLE: &str = "aa:aar ab:abk ae:ave af:afr ak:aka am:amh an:arg ar:ara as:asm av:ava ay:aym az:aze ba:bak be:bel bg:bul bh:bih bi:bis bm:bam bn:ben bo:bod,tib br:bre bs:bos ca:cat ce:che ch:cha co:cos cr:cre cs:ces,cze cu:chu cv:chv cy:cym,wel da:dan de:deu,ger dv:div dz:dzo ee:ewe el:ell,gre en:eng eo:epo es:spa et:est eu:eus,baq fa:fas,per ff:ful fi:fin fj:fij fo:fao fr:fra,fre fy:fry ga:gle gd:gla gl:glg gn:grn gu:guj gv:glv ha:hau he:heb,iw hi:hin ho:hmo hr:hrv ht:hat hu:hun hy:hye,arm hz:her ia:ina id:ind,in ie:ile ig:ibo ii:iii ik:ipk io:ido is:isl,ice it:ita iu:iku ja:jpn jv:jav ka:kat,geo kg:kon ki:kik kj:kua kk:kaz kl:kal km:khm kn:kan ko:kor kr:kau ks:kas ku:kur kv:kom kw:cor ky:kir la:lat lb:ltz lg:lug li:lim ln:lin lo:lao lt:lit lu:lub lv:lav mg:mlg mh:mah mi:mri,mao mk:mkd,mac ml:mal mn:mon mr:mar ms:msa,may mt:mlt my:mya,bur na:nau nb:nob nd:nde ne:nep ng:ndo nl:nld,dut nn:nno no:nor nr:nbl nv:nav ny:nya oc:oci oj:oji om:orm or:ori os:oss pa:pan pi:pli pl:pol ps:pus pt:por qu:que rm:roh rn:run ro:ron,rum,mo,mol ru:rus rw:kin sa:san sc:srd sd:snd se:sme sg:sag si:sin sk:slk,slo sl:slv sm:smo sn:sna so:som sq:sqi,alb sr:srp ss:ssw st:sot su:sun sv:swe sw:swa ta:tam te:tel tg:tgk th:tha ti:tir tk:tuk tl:tgl tn:tsn to:ton tr:tur ts:tso tt:tat tw:twi ty:tah ug:uig uk:ukr ur:urd uz:uzb ve:ven vi:vie vo:vol wa:wln wo:wol xh:xho yi:yid,ji yo:yor za:zha zh:zho,chi zu:zul";

/// The short code for any code of a language, if it has one.
fn short(code: &str) -> Option<&'static str> {
    TABLE
        .split_ascii_whitespace()
        .filter_map(|e| e.split_once(':'))
        .find_map(|(two, others)| (two == code || others.split(',').any(|o| o == code)).then_some(two))
}

/// A tag in its usual form: the shortest code for the language, a script in title case and a region in capitals ("GER"
/// is "de", "pt_br" is "pt-BR"). None for something that isn't a language tag at all.
pub fn canonical(tag: &str) -> Option<String> {
    let tag = tag.trim();
    let parts: Vec<&str> = tag.split(['-', '_']).collect();
    let well_formed = tag.len() <= 35
        && parts.iter().enumerate().all(|(i, p)| {
            if i == 0 {
                (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic())
            } else {
                (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric())
            }
        });
    // A long first part on its own is a word ("English"), not a code.
    if !well_formed || (parts.len() == 1 && parts[0].len() > 3) {
        return None;
    }
    let base = parts[0].to_ascii_lowercase();
    let mut out = short(&base).map_or(base, str::to_owned);
    for p in &parts[1..] {
        out.push('-');
        let letters = p.bytes().all(|b| b.is_ascii_alphabetic());
        if p.len() == 4 && letters {
            out.push_str(&p[..1].to_ascii_uppercase());
            out.push_str(&p[1..].to_ascii_lowercase());
        } else if (p.len() == 2 && letters) || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())) {
            out.push_str(&p.to_ascii_uppercase());
        } else {
            out.push_str(&p.to_ascii_lowercase());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::canonical;

    #[test]
    fn usual_forms() {
        for (from, to) in
            [("GER", "de"), ("pt_br", "pt-BR"), ("chi-hant", "zh-Hant"), ("es-419", "es-419"), ("yue", "yue")]
        {
            assert_eq!(canonical(from).as_deref(), Some(to), "{from}");
        }
        for bad in ["", "English", "!!", "a", "german language"] {
            assert_eq!(canonical(bad), None, "{bad}");
        }
    }
}
