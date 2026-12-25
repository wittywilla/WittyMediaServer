// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a camera noted in a photo: when it was taken, with what, how large it is and where. The scan reads it from the
//! head of the file and keeps it, and a photo that was in the library before is read at the next scan, or when someone
//! asks for it first. The place is personal data: only [`Library::photo_details`] gives it, to who may see the photo.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use exif::{Exif, In, Tag, Value};
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use super::job::{R, Runner};
use crate::{Error, ItemKind, Library, items};

/// How much of a TIFF, which most RAW files are, is read: its notes lie at the start, and the picture is large.
const TIFF_HEAD: u64 = 8 << 20;
/// The longest name of a camera or lens kept, in characters.
const LONGEST: usize = 120;

/// What is known of a photo from its own file. Everything a file didn't say is none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoFacts {
    /// When it was taken by the camera's clock, `YYYY-MM-DDTHH:MM:SS`, with `+HH:MM` when the camera noted that.
    pub taken_at: Option<String>,
    /// Who made the camera.
    pub make: Option<String>,
    /// The camera.
    pub model: Option<String>,
    /// The lens.
    pub lens: Option<String>,
    /// How long the shutter was open, in seconds: `1/250` or `2.5`.
    pub exposure_time: Option<String>,
    /// The f-number.
    pub aperture: Option<f64>,
    /// The sensitivity.
    pub iso: Option<i64>,
    /// The focal length in millimetres.
    pub focal_mm: Option<f64>,
    /// Width in pixels, as it is looked at.
    pub width: Option<i64>,
    /// Height in pixels, as it is looked at.
    pub height: Option<i64>,
    /// Where it was taken: degrees north and east.
    pub place: Option<(f64, f64)>,
    /// Who is in it, by the names a photo program wrote into the file.
    pub people: Vec<String>,
    /// The size of its file.
    pub size_bytes: i64,
    /// How far clockwise the original is to be turned to be upright: 0, 90, 180 or 270, from its orientation tag and
    /// any turn a person made. Only [`Library::photo_details`] fills it in; it isn't kept with the rest.
    pub rotation: u32,
}

// ---------------------------------------------------------------------------
// Reading a file
// ---------------------------------------------------------------------------

/// The notes at the head of a file, when it has any that can be understood.
fn notes(file: &mut BufReader<File>) -> std::io::Result<Option<Exif>> {
    let mut head = Vec::new();
    file.by_ref().take(4).read_to_end(&mut head)?;
    file.seek(SeekFrom::Start(0))?;
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let found = if matches!(head.as_slice(), b"II*\0" | b"MM\0*") {
        let mut start = Vec::new();
        file.by_ref().take(TIFF_HEAD).read_to_end(&mut start)?;
        reader.read_raw(start)
    } else {
        reader.read_from_container(file)
    };
    Ok(found.or_else(|e| e.distill_partial_result(|_| {})).ok())
}

/// How far clockwise an orientation tag says to turn the picture. Some values mirror it too, which isn't said here.
fn tag_turn(orientation: Option<i64>) -> u32 {
    match orientation {
        Some(3 | 4) => 180,
        Some(5 | 6) => 90,
        Some(7 | 8) => 270,
        _ => 0,
    }
}

/// [`tag_turn`] of a file; 0 when it can't be read. Call from a thread that may block.
fn file_turn(path: &Path) -> u32 {
    let found = File::open(path).and_then(|file| notes(&mut BufReader::new(file)));
    tag_turn(found.ok().flatten().and_then(|e| uint(&e, Tag::Orientation)))
}

/// Reads a photo's notes. A file that has none, or can't be understood, has no facts; one that can't be opened is an
/// error, so that it is tried again. Call from a thread that may block.
fn read(path: &Path) -> std::io::Result<PhotoFacts> {
    let mut file = BufReader::new(File::open(path)?);
    let found = notes(&mut file)?;
    let mut facts = found.as_ref().map(noted).unwrap_or_default();
    facts.people = super::photo_names::read(&mut file)?;
    // The picture's own header knows its size best; the notes are for what isn't read here (HEIF, RAW).
    file.seek(SeekFrom::Start(0))?;
    let own = wms_pictures::read_header(&mut file).ok().map(|h| (i64::from(h.width), i64::from(h.height)));
    let size = own.or_else(|| {
        let side = |tag| found.as_ref().and_then(|e| uint(e, tag)).filter(|n| *n > 0);
        Some((side(Tag::PixelXDimension)?, side(Tag::PixelYDimension)?))
    });
    if let Some((w, h)) = size {
        let sideways = found.as_ref().and_then(|e| uint(e, Tag::Orientation)).is_some_and(|o| (5..=8).contains(&o));
        (facts.width, facts.height) = if sideways { (Some(h), Some(w)) } else { (Some(w), Some(h)) };
    }
    Ok(facts)
}

fn noted(e: &Exif) -> PhotoFacts {
    PhotoFacts {
        taken_at: taken(e, Tag::DateTimeOriginal, Tag::OffsetTimeOriginal)
            .or_else(|| taken(e, Tag::DateTimeDigitized, Tag::OffsetTimeDigitized)),
        make: text(e, Tag::Make),
        model: text(e, Tag::Model),
        lens: text(e, Tag::LensModel),
        exposure_time: ratio(e, Tag::ExposureTime).and_then(|(n, d)| shutter(n, d)),
        aperture: positive(e, Tag::FNumber),
        iso: uint(e, Tag::PhotographicSensitivity).filter(|n| *n > 0),
        focal_mm: positive(e, Tag::FocalLength),
        place: place(e),
        ..PhotoFacts::default()
    }
}

fn ascii(e: &Exif, tag: Tag) -> Option<&[u8]> {
    match &e.get_field(tag, In::PRIMARY)?.value {
        Value::Ascii(parts) => parts.first().map(Vec::as_slice),
        _ => None,
    }
}

fn text(e: &Exif, tag: Tag) -> Option<String> {
    let said = String::from_utf8_lossy(ascii(e, tag)?).into_owned();
    let said: String = said.chars().filter(|c| !c.is_control()).take(LONGEST).collect();
    Some(said.trim().to_owned()).filter(|t| !t.is_empty())
}

fn uint(e: &Exif, tag: Tag) -> Option<i64> {
    e.get_field(tag, In::PRIMARY)?.value.get_uint(0).map(i64::from)
}

fn ratio(e: &Exif, tag: Tag) -> Option<(u32, u32)> {
    match &e.get_field(tag, In::PRIMARY)?.value {
        Value::Rational(v) => v.first().map(|r| (r.num, r.denom)).filter(|(n, d)| *n > 0 && *d > 0),
        _ => None,
    }
}

fn positive(e: &Exif, tag: Tag) -> Option<f64> {
    let (n, d) = ratio(e, tag)?;
    Some((f64::from(n) / f64::from(d) * 100.0).round() / 100.0).filter(|v| *v > 0.0)
}

/// A shutter's time as photographers write it.
fn shutter(num: u32, denom: u32) -> Option<String> {
    let seconds = f64::from(num) / f64::from(denom);
    if seconds < 0.3 {
        return Some(format!("1/{}", (1.0 / seconds).round()));
    }
    Some(format!("{}", (seconds * 10.0).round() / 10.0))
}

fn taken(e: &Exif, at: Tag, offset: Tag) -> Option<String> {
    let mut t = exif::DateTime::from_ascii(ascii(e, at)?).ok()?;
    if let Some(offset) = ascii(e, offset) {
        // One that can't be read is as good as none.
        let _ = t.parse_offset(offset);
    }
    let part = |n: u8| i8::try_from(n).ok();
    let day = jiff::civil::DateTime::new(
        i16::try_from(t.year).ok().filter(|y| *y > 0)?,
        part(t.month)?,
        part(t.day)?,
        part(t.hour)?,
        part(t.minute)?,
        part(t.second)?,
        0,
    );
    let day = day.ok()?.strftime("%Y-%m-%dT%H:%M:%S").to_string();
    Some(match t.offset.filter(|o| o.unsigned_abs() < 24 * 60) {
        Some(o) => {
            let (sign, o) = (if o < 0 { '-' } else { '+' }, o.unsigned_abs());
            format!("{day}{sign}{:02}:{:02}", o / 60, o % 60)
        }
        None => day,
    })
}

/// Where it was taken. Half a place, one off the globe, and the 0, 0 a phone without a fix writes, are none.
fn place(e: &Exif) -> Option<(f64, f64)> {
    let degrees = |tag, side, below: u8| -> Option<f64> {
        let Value::Rational(v) = &e.get_field(tag, In::PRIMARY)?.value else { return None };
        let part = |n: usize| match v.get(n) {
            Some(r) if r.denom > 0 => Some(f64::from(r.num) / f64::from(r.denom)),
            // Degrees may have the rest in them already.
            None | Some(_) if n > 0 => Some(0.0),
            _ => None,
        };
        let at = part(0)? + part(1)? / 60.0 + part(2)? / 3600.0;
        let letter = ascii(e, side)?.first()?.to_ascii_uppercase();
        Some(if letter == below { -at } else { at })
    };
    let north = degrees(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S')?;
    let east = degrees(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W')?;
    let fine = north.abs() <= 90.0 && east.abs() <= 180.0 && (north, east) != (0.0, 0.0);
    fine.then_some((north, east))
}

// ---------------------------------------------------------------------------
// Keeping it
// ---------------------------------------------------------------------------

/// A photo's file, to read or as it was read.
struct Source {
    item: i64,
    path: PathBuf,
    size: i64,
    modified: i64,
}

fn keep(c: &Connection, of: &Source, f: &PhotoFacts) -> Result<(), Error> {
    // Not for a title that went meanwhile.
    c.execute(
        "INSERT OR REPLACE INTO photo_facts (item_id, size, modified, taken_at, make, model, lens, exposure_time,
           aperture, iso, focal_mm, width, height, latitude, longitude)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15
         WHERE EXISTS (SELECT 1 FROM items WHERE id = ?1)",
        params![
            of.item,
            of.size,
            of.modified,
            f.taken_at,
            f.make,
            f.model,
            f.lens,
            f.exposure_time,
            f.aperture,
            f.iso,
            f.focal_mm,
            f.width,
            f.height,
            f.place.map(|p| p.0),
            f.place.map(|p| p.1),
        ],
    )?;
    c.execute("DELETE FROM photo_people WHERE item_id = ?1", [of.item])?;
    let mut name = c.prepare_cached(
        "INSERT OR IGNORE INTO photo_people (item_id, name) SELECT id, ?2 FROM items WHERE id = ?1",
    )?;
    for person in &f.people {
        name.execute(params![of.item, person])?;
    }
    Ok(())
}

fn kept(r: &Row<'_>) -> wms_db::rusqlite::Result<PhotoFacts> {
    let (north, east): (Option<f64>, Option<f64>) = (r.get(10)?, r.get(11)?);
    Ok(PhotoFacts {
        taken_at: r.get(0)?,
        make: r.get(1)?,
        model: r.get(2)?,
        lens: r.get(3)?,
        exposure_time: r.get(4)?,
        aperture: r.get(5)?,
        iso: r.get(6)?,
        focal_mm: r.get(7)?,
        width: r.get(8)?,
        height: r.get(9)?,
        place: north.zip(east),
        people: Vec::new(),
        size_bytes: r.get(12)?,
        rotation: 0,
    })
}

/// Reads the photos among these files of a folder that haven't been read as they are now.
pub(crate) async fn read_new(r: &mut Runner, paths: Vec<String>) -> R<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let unread = r
        .read(move |c| {
            let mut q = c.prepare_cached(
                "SELECT i.id, m.path, m.size, m.modified FROM json_each(?1) asked
                 JOIN media_files m ON m.path = asked.value JOIN items i ON i.id = m.item_id
                 LEFT JOIN photo_facts f ON f.item_id = i.id
                 WHERE i.kind = 'photo' AND m.part = 0 AND m.missing = 0
                   AND (f.item_id IS NULL OR f.size <> m.size OR f.modified <> m.modified)",
            )?;
            let rows = q.query_map([serde_json::json!(paths).to_string()], |r| {
                Ok(Source {
                    item: r.get(0)?,
                    path: r.get::<_, String>(1)?.into(),
                    size: r.get(2)?,
                    modified: r.get(3)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut found = Vec::with_capacity(unread.len());
    for source in unread {
        r.point().await?;
        let path = source.path.clone();
        // One that can't be opened now is tried again at the next scan.
        if let Ok(facts) = r.blocking(move || read(&path)).await? {
            found.push((source, facts));
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    r.write(move |tx| found.iter().try_for_each(|(source, facts)| keep(tx, source, facts))).await
}

impl Library {
    /// What is known of a photo the viewer may see, the place it was taken among it for who may see places. Anything else, a title that isn't a
    /// photo too, isn't there.
    pub async fn photo_details(&self, viewer: &Viewer, id: i64) -> Result<PhotoFacts, Error> {
        let (facts, path) = self.noted_facts(viewer, id).await?;
        // The same two turns the sized copy gets: the camera's, then the person's.
        let by_hand = self.photo_rotation(viewer, id).await?.unwrap_or(0);
        let by_tag = tokio::task::spawn_blocking(move || file_turn(&path)).await.unwrap_or(0);
        let place = facts.place.filter(|_| viewer.limits.can(wms_core::Feature::SeePlaces));
        Ok(PhotoFacts { rotation: (by_tag + by_hand % 360) % 360, place, ..facts })
    }

    /// What is kept of a photo's notes, read now if it wasn't, and where its file is.
    async fn noted_facts(&self, viewer: &Viewer, id: i64) -> Result<(PhotoFacts, PathBuf), Error> {
        let viewer = viewer.clone();
        let (source, known) = self
            .db
            .read(move |c| {
                if items::get(c, &viewer, id)?.kind != ItemKind::Photo {
                    return Err(Error::NotFound);
                }
                let source = c
                    .query_row(
                        "SELECT path, size, modified FROM media_files WHERE item_id = ?1 AND part = 0 AND missing = 0",
                        [id],
                        |r| {
                            let path: String = r.get(0)?;
                            Ok(Source { item: id, path: path.into(), size: r.get(1)?, modified: r.get(2)? })
                        },
                    )
                    .optional()?
                    .ok_or(Error::NotFound)?;
                let known = c
                    .query_row(
                        "SELECT taken_at, make, model, lens, exposure_time, aperture, iso, focal_mm, width, height,
                           latitude, longitude, size FROM photo_facts WHERE item_id = ?1 AND size = ?2 AND modified = ?3",
                        params![id, source.size, source.modified],
                        kept,
                    )
                    .optional()?;
                let mut names = c.prepare_cached("SELECT name FROM photo_people WHERE item_id = ?1 ORDER BY name")?;
                let people = names.query_map([id], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
                let known = known.map(|k| PhotoFacts { people, ..k });
                Ok::<_, Error>((source, known))
            })
            .await?;
        if let Some(known) = known {
            return Ok((known, source.path));
        }
        let (path, at) = (source.path.clone(), source.path.clone());
        let size_bytes = source.size;
        match tokio::task::spawn_blocking(move || read(&path)).await {
            Ok(Ok(facts)) => {
                let facts = PhotoFacts { size_bytes, ..facts };
                let new = facts.clone();
                self.db.write(move |tx| keep(tx, &source, &new)).await?;
                Ok((facts, at))
            }
            // Its drive may be away: what the library knows is all there is for now.
            _ => Ok((PhotoFacts { size_bytes, ..PhotoFacts::default() }, at)),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use exif::experimental::Writer;
    use exif::{Field, Rational};

    use super::*;

    fn field(tag: Tag, value: Value) -> Field {
        Field { tag, ifd_num: In::PRIMARY, value }
    }

    fn words(s: &str) -> Value {
        Value::Ascii(vec![s.as_bytes().to_vec()])
    }

    fn ratios(list: &[(u32, u32)]) -> Value {
        Value::Rational(list.iter().map(|(num, denom)| Rational { num: *num, denom: *denom }).collect())
    }

    /// The notes a camera with these would write.
    fn written(fields: &[Field]) -> Exif {
        let mut w = Writer::new();
        fields.iter().for_each(|f| w.push_field(f));
        let mut out = std::io::Cursor::new(Vec::new());
        w.write(&mut out, false).unwrap();
        exif::Reader::new().read_raw(out.into_inner()).unwrap()
    }

    #[test]
    fn a_cameras_notes_are_read() {
        let f = noted(&written(&[
            field(Tag::Make, words("Paper Optics ")),
            field(Tag::Model, words("Lantern 3")),
            field(Tag::DateTimeOriginal, words("2024:05:06 07:08:09")),
            field(Tag::OffsetTimeOriginal, words("-03:30")),
            field(Tag::ExposureTime, ratios(&[(10, 2500)])),
            field(Tag::FNumber, ratios(&[(28, 10)])),
            field(Tag::PhotographicSensitivity, Value::Short(vec![400])),
            field(Tag::FocalLength, ratios(&[(35, 1)])),
            field(Tag::GPSLatitudeRef, words("S")),
            field(Tag::GPSLatitude, ratios(&[(10, 1), (30, 1), (0, 1)])),
            field(Tag::GPSLongitudeRef, words("E")),
            field(Tag::GPSLongitude, ratios(&[(20, 1), (15, 1), (0, 1)])),
        ]));
        assert_eq!((f.make.as_deref(), f.model.as_deref()), (Some("Paper Optics"), Some("Lantern 3")));
        assert_eq!(f.taken_at.as_deref(), Some("2024-05-06T07:08:09-03:30"));
        assert_eq!(
            (f.exposure_time.as_deref(), f.aperture, f.iso, f.focal_mm),
            (Some("1/250"), Some(2.8), Some(400), Some(35.0))
        );
        assert_eq!(f.place, Some((-10.5, 20.25)));
    }

    #[test]
    fn a_files_orientation_says_how_far_to_turn_it() {
        let turns: Vec<u32> = (1..=8).map(|o| tag_turn(Some(o))).collect();
        assert_eq!(turns, [0, 0, 180, 180, 90, 90, 270, 270]);
        assert_eq!(tag_turn(None), 0);

        // A TIFF's notes are its own head, so this is a file with a camera held on its side.
        let mut w = Writer::new();
        let held = field(Tag::Orientation, Value::Short(vec![6]));
        w.push_field(&held);
        let mut out = std::io::Cursor::new(Vec::new());
        w.write(&mut out, false).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("sideways.tif");
        std::fs::write(&at, out.into_inner()).unwrap();
        assert_eq!(file_turn(&at), 90);
        assert_eq!(file_turn(&dir.path().join("gone.jpg")), 0);
    }

    #[test]
    fn what_makes_no_sense_is_left_out() {
        let f = noted(&written(&[
            field(Tag::DateTimeOriginal, words("0000:00:00 00:00:00")),
            field(Tag::ExposureTime, ratios(&[(1, 0)])),
            field(Tag::GPSLatitudeRef, words("N")),
            field(Tag::GPSLatitude, ratios(&[(0, 1), (0, 1), (0, 1)])),
            field(Tag::GPSLongitudeRef, words("E")),
            field(Tag::GPSLongitude, ratios(&[(0, 1), (0, 1), (0, 1)])),
        ]));
        assert_eq!(f, PhotoFacts::default());
        assert_eq!(shutter(5, 2).as_deref(), Some("2.5"));
        assert_eq!(shutter(30, 1).as_deref(), Some("30"));
    }
}
