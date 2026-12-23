//! TIFF: the file is itself an EXIF-style structure. Cleaning and editing
//! never move the picture: the new directories (one per page, with their Exif
//! and GPS directories) are appended to the file and the header points at
//! them; the old directory tables and the values that were removed are zeroed,
//! except where they share bytes with the strips or tiles.
//!
//! DNG raw photos are TIFF files too and are cleaned like them, keeping the
//! data a raw converter needs. The camera makers' own raw formats only look
//! like TIFF: they hold undocumented offsets, so they are shown but never
//! written.

use super::exif::{Exif, IfdKind};
use super::imgutil::{self, finish, read_file, text_of, write_file};
use super::{iptc, xmp};
use crate::detect;
use crate::meta::{Category, CleanOptions, Edit, EditKey, Extract, Field, Result};
use std::collections::HashSet;
use std::path::Path;

const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arq", "arw", "cr2", "dcr", "dcs", "erf", "fff", "iiq", "k25", "kdc", "mef", "mos",
    "nef", "nrw", "pef", "sr2", "srf", "srw",
];

const RAW_MESSAGE: &str = "This is a camera raw file. MetaForge shows what is inside but does not change it, because its picture could be lost. Export it as DNG or JPEG and clean that.";

/// A raw photo in a camera maker's own format (not DNG).
fn is_maker_raw(path: &Path, b: &[u8], x: &Exif) -> bool {
    !x.is_dng()
        && (RAW_EXTENSIONS.contains(&detect::extension(path).as_str())
            || b.get(8..10) == Some(b"CR")
            || (x.find(IfdKind::Ifd0, 0x014A).is_some() && x.find(IfdKind::Exif, 0x927C).is_some()))
}

/// The pages of the file, in order.
fn parse(b: &[u8]) -> Result<Vec<Exif>> {
    if b.len() >= 4 && (b.starts_with(b"II+\0") || b.starts_with(b"MM\0+")) {
        return Err("BigTIFF files are not supported yet.".into());
    }
    if !(b.starts_with(b"II*\0") || b.starts_with(b"MM\0*")) {
        return Err("This is not a TIFF picture.".into());
    }
    let first = Exif::parse_tiff(b).ok_or_else(|| "The TIFF file is damaged.".to_string())?;
    let mut seen = HashSet::from([first.tables[0].0]);
    let mut next = first.next_page;
    let mut pages = vec![first];
    while next != 0 {
        if !seen.insert(next) {
            return Err("The TIFF file is damaged (its pages run in a circle).".into());
        }
        // What cannot be read stays linked as it is.
        let Some(page) = Exif::parse_page(b, next) else {
            break;
        };
        next = page.next_page;
        pages.push(page);
    }
    Ok(pages)
}

pub fn read(path: &Path) -> Result<Extract> {
    let b = read_file(path)?;
    let pages = parse(&b)?;
    let x = &pages[0];
    let raw = is_maker_raw(path, &b, x);
    let mut ex = Extract {
        editable: vec![
            EditKey::Title,
            EditKey::Author,
            EditKey::Copyright,
            EditKey::Description,
            EditKey::Keywords,
            EditKey::DateTaken,
            EditKey::Gps,
        ],
        ..Extract::default()
    };
    if raw {
        ex.editable.clear();
        ex.notes.push(RAW_MESSAGE.into());
    }
    if let Some((w, h)) = x.dimensions() {
        ex.fields.push(imgutil::dims_field(w as u64, h as u64));
    }
    ex.fields.extend(x.fields());
    if x.is_dng() {
        if let Some(e) = x.find(IfdKind::Ifd0, 0xC614) {
            ex.fields.push(
                Field::new(
                    "exif:0xC614",
                    "Camera type (raw converters need it)",
                    text_of(&e.data),
                    Category::Technical,
                    "DNG",
                )
                .fixed(),
            );
        }
    }
    if pages.len() > 1 {
        // Scanners write the same details on every page: show each once.
        let mut seen: HashSet<(String, String)> = ex
            .fields
            .iter()
            .map(|f| (f.id.clone(), f.value.clone()))
            .collect();
        for (i, page) in pages.iter().enumerate().skip(1) {
            for mut f in page.fields() {
                if f.category == Category::Technical
                    || !seen.insert((f.id.clone(), f.value.clone()))
                {
                    continue;
                }
                f.id = format!("page{}:{}", i + 1, f.id);
                f.label = format!("{} (page {})", f.label, i + 1);
                f.edit = None;
                ex.fields.push(f);
            }
        }
        ex.notes.push(format!(
            "This file has {} pages. Cleaning covers all of them; edits change the first page.",
            pages.len()
        ));
    }
    if pages.last().is_some_and(|x| x.next_page != 0) {
        ex.notes.push(format!(
            "Page {} is damaged; it is not shown and stays as it is.",
            pages.len() + 1
        ));
    }
    finish(&mut ex);
    Ok(ex)
}

/// The strip or tile data ranges of one page.
fn image_ranges(x: &Exif) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for (offs, counts) in [(0x0111, 0x0117), (0x0144, 0x0145), (0x0201, 0x0202)] {
        let (Some(o), Some(c)) = (x.find(IfdKind::Ifd0, offs), x.find(IfdKind::Ifd0, counts))
        else {
            continue;
        };
        for i in 0..o.count.min(c.count) as usize {
            if let (Some(a), Some(n)) = (x.uint(o, i), x.uint(c, i)) {
                out.push((a as u64, n as u64));
            }
        }
    }
    out
}

/// The original file with the directories of the `new` pages appended and the
/// header pointing at them; freed bytes of the `old` pages are zeroed.
fn write_appended(orig: &[u8], old: &[Exif], new: &[Exif]) -> Vec<u8> {
    let mut out = orig.to_vec();
    // What must survive, as sorted ranges without overlaps.
    let mut protected: Vec<(u64, u64)> = vec![(0, 8)];
    for x in new {
        let used = x.used_ranges().into_iter();
        let used = used.map(|(a, n)| (a as u64, n as u64));
        protected.extend(
            image_ranges(x)
                .into_iter()
                .chain(used)
                .map(|(a, n)| (a, a + n)),
        );
    }
    protected.sort_unstable();
    protected.dedup_by(|b, a| {
        let joins = b.0 <= a.1;
        if joins {
            a.1 = a.1.max(b.1);
        }
        joins
    });
    let overlaps = |a: u64, n: u64| {
        let i = protected.partition_point(|&(_, end)| end <= a);
        protected.get(i).is_some_and(|&(start, _)| start < a + n)
    };
    let kept: HashSet<(u32, u32)> = new.iter().flat_map(|x| x.used_ranges()).collect();
    for x in old {
        for (a, n) in x.freed_ranges(&kept) {
            let (a, n) = (a as u64, n as u64);
            if !overlaps(a, n) && a + n <= out.len() as u64 {
                out[a as usize..(a + n) as usize].fill(0);
            }
        }
    }
    let mut next = new.last().map_or(0, |x| x.next_page);
    for x in new.iter().rev() {
        let mut x = x.clone();
        x.next_page = next;
        next = x.emit(&mut out);
    }
    let b = if new[0].le {
        next.to_le_bytes()
    } else {
        next.to_be_bytes()
    };
    out[4..8].copy_from_slice(&b);
    out
}

pub fn clean(src: &Path, dst: &Path, opts: &CleanOptions) -> Result<()> {
    let b = read_file(src)?;
    let old = parse(&b)?;
    if is_maker_raw(src, &b, &old[0]) {
        return Err(RAW_MESSAGE.into());
    }
    let mut new = old.clone();
    for page in &mut new {
        page.strip(opts);
    }
    write_file(dst, &write_appended(&b, &old, &new))
}

fn edit_model(x: &Exif, edits: &[Edit]) -> Result<Exif> {
    let mut y = x.clone();
    y.apply_edits(edits)?;
    let any_set = edits
        .iter()
        .any(|e| e.value.as_deref().is_some_and(|v| !v.trim().is_empty()));
    let old = y.find(IfdKind::Ifd0, 0x02BC).map(|e| text_of(&e.data));
    if old.is_some() || any_set {
        let packet = xmp::apply_edits(old.as_deref(), edits)?;
        y.set(IfdKind::Ifd0, Exif::bytes(0x02BC, 1, packet.into_bytes()));
    }
    if let Some(e) = y.find(IfdKind::Ifd0, 0x83BB) {
        match iptc::edit_iim(&e.data, edits)? {
            Some(d) => y.set(IfdKind::Ifd0, Exif::bytes(0x83BB, 7, d)),
            None => y.remove(IfdKind::Ifd0, 0x83BB),
        }
    }
    if let Some(e) = y.find(IfdKind::Ifd0, 0x8649) {
        match iptc::edit_irb(&e.data, edits)? {
            Some(d) => y.set(IfdKind::Ifd0, Exif::bytes(0x8649, 1, d)),
            None => y.remove(IfdKind::Ifd0, 0x8649),
        }
    }
    Ok(y)
}

pub fn edit(src: &Path, dst: &Path, edits: &[Edit]) -> Result<()> {
    let b = read_file(src)?;
    let old = parse(&b)?;
    if is_maker_raw(src, &b, &old[0]) {
        return Err(RAW_MESSAGE.into());
    }
    let mut new = old.clone();
    new[0] = edit_model(&old[0], edits)?;
    write_file(dst, &write_appended(&b, &old, &new))
}

/// A small TIFF with known invented metadata (EXIF, GPS, XMP, IPTC, ICC).
pub fn sample() -> Vec<u8> {
    let base = imgutil::encode_sample(image::ImageFormat::Tiff);
    let x = parse(&base)
        .expect("the encoder writes a valid TIFF")
        .remove(0);
    let s = super::exif::sample(None);
    let mut y = x.clone();
    for e in s.ifd0.iter().chain([
        &Exif::bytes(0x02BC, 1, xmp::sample().into_bytes()),
        &Exif::bytes(0x8773, 7, super::icc::sample()),
        &Exif::bytes(0x83BB, 7, iptc::sample_iim()),
    ]) {
        y.set(IfdKind::Ifd0, e.clone());
    }
    y.exif = s.exif;
    y.gps = s.gps;
    y.interop = s.interop;
    write_appended(&base, &[x], &[y])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::imgutil::sample_values as s;
    use crate::formats::imgutil::testkit::*;
    use crate::meta::Category;

    fn strips(b: &[u8]) -> Vec<u8> {
        let x = parse(b).unwrap();
        image_ranges(&x[0])
            .into_iter()
            .flat_map(|(a, n)| b[a as usize..(a + n) as usize].to_vec())
            .collect()
    }

    #[test]
    fn reads_everything() {
        let t = Tmp::new("tiff-read");
        let b = sample();
        let ex = read(&t.file("a.tif", &b)).unwrap();
        assert_eq!(value(&ex, "image:size"), Some("64 x 48 pixels"));
        assert_eq!(value(&ex, "exif:0x0110"), Some(s::MODEL));
        assert_eq!(value(&ex, "exif:0xA431"), Some(s::SERIAL));
        assert_eq!(value(&ex, "xmp:dc:title"), Some(s::TITLE_KU));
        assert_eq!(value(&ex, "iptc:2:90"), Some(s::CITY));
        assert_eq!(value(&ex, "icc:desc"), Some("Test RGB profile"));
        assert!(ex.gps.is_some());
        assert_eq!(ex.taken.as_deref(), Some(s::TAKEN));
        same_pixels(&imgutil::encode_sample(image::ImageFormat::Tiff), &b);
    }

    #[test]
    fn clean_is_lossless_and_complete() {
        clean_suite("tiff-clean", &sample(), "tif", read, clean);
        let t = Tmp::new("tiff-lossless");
        let src = t.file("a.tif", &sample());
        let dst = t.path("b.tif");
        let mut o = CleanOptions::everything();
        o.keep_orientation = false;
        o.keep_color_profile = false;
        clean(&src, &dst, &o).unwrap();
        let (a, b) = (std::fs::read(&src).unwrap(), std::fs::read(&dst).unwrap());
        assert_eq!(strips(&a), strips(&b));
        same_pixels(&a, &b);
        let ex = read(&dst).unwrap();
        assert_eq!(ex.fields.len(), 1, "{:?}", ex.fields);
        // The removed values are gone from the bytes too, not just unlinked.
        for needle in [
            s::SERIAL.as_bytes(),
            s::ARTIST.as_bytes(),
            s::CITY.as_bytes(),
        ] {
            assert!(
                !b.windows(needle.len()).any(|w| w == needle),
                "{:?}",
                std::str::from_utf8(needle)
            );
        }
    }

    #[test]
    fn partial_clean_and_keep_options() {
        let t = Tmp::new("tiff-partial");
        let src = t.file("a.tif", &sample());
        let dst = t.path("b.tif");
        clean(
            &src,
            &dst,
            &CleanOptions::only(&[Category::Location, Category::People]),
        )
        .unwrap();
        let ex = read(&dst).unwrap();
        assert!(ex.gps.is_none() && !has(&ex, "exif:0x013B") && !has(&ex, "iptc:2:90"));
        assert_eq!(value(&ex, "exif:0x0110"), Some(s::MODEL));
        assert_eq!(ex.taken.as_deref(), Some(s::TAKEN));
        same_pixels(&std::fs::read(&src).unwrap(), &std::fs::read(&dst).unwrap());

        clean(&src, &dst, &CleanOptions::everything()).unwrap();
        let ex = read(&dst).unwrap();
        assert!(has(&ex, "exif:0x0112") && has(&ex, "icc:desc"));
    }

    #[test]
    fn edit_round_trip() {
        edit_suite("tiff-edit", &sample(), "tif", read, edit);
        let t = Tmp::new("tiff-edit-bare");
        let bare = imgutil::encode_sample(image::ImageFormat::Tiff);
        let src = t.file("a.tif", &bare);
        let dst = t.path("b.tif");
        edit(&src, &dst, &[Edit::set(EditKey::Title, s::TITLE_KU)]).unwrap();
        let b = std::fs::read(&dst).unwrap();
        assert_eq!(
            value(&read(&dst).unwrap(), "xmp:dc:title"),
            Some(s::TITLE_KU)
        );
        assert_eq!(strips(&bare), strips(&b));
        same_pixels(&bare, &b);
    }

    /// `sample()` with a second page that shares the picture data.
    fn two_pages() -> Vec<u8> {
        let b = sample();
        let one = parse(&b).unwrap();
        let mut two = one[0].clone();
        for e in &mut two.ifd0 {
            // Own values, away from the first page's.
            if e.tag != 0x0111 && e.tag != 0x0117 {
                e.src = None;
            }
        }
        two.exif.iter_mut().for_each(|e| e.src = None);
        two.gps.iter_mut().for_each(|e| e.src = None);
        two.set(IfdKind::Ifd0, Exif::ascii(0x013B, "Second Scanner Person"));
        write_appended(&b, &one, &[one[0].clone(), two])
    }

    #[test]
    fn every_page_is_shown_and_cleaned() {
        let t = Tmp::new("tiff-pages");
        let b = two_pages();
        assert_eq!(parse(&b).unwrap().len(), 2);
        let src = t.file("a.tif", &b);
        let ex = read(&src).unwrap();
        assert_eq!(
            value(&ex, "page2:exif:0x013B"),
            Some("Second Scanner Person")
        );
        // The same on both pages: shown once.
        assert!(!has(&ex, "page2:exif:0x0110"));
        let dst = t.path("b.tif");
        for o in [
            CleanOptions::everything(),
            CleanOptions::only(&[Category::People]),
        ] {
            clean(&src, &dst, &o).unwrap();
            let c = std::fs::read(&dst).unwrap();
            let pages = parse(&c).unwrap();
            assert_eq!(pages.len(), 2);
            assert!(!c.windows(14).any(|w| w == b"Second Scanner"));
            assert!(!has(&read(&dst).unwrap(), "page2:exif:0x013B"));
            assert_eq!(strips(&b), strips(&c));
            assert_eq!(image_ranges(&pages[0]), image_ranges(&pages[1]));
            same_pixels(&b, &c);
        }
        // An edit of page 1 leaves page 2 alone.
        edit(&src, &dst, &[Edit::set(EditKey::Author, "New")]).unwrap();
        let ex = read(&dst).unwrap();
        assert_eq!(
            value(&ex, "page2:exif:0x013B"),
            Some("Second Scanner Person")
        );
        // Pages in a circle are damage, not an endless loop.
        let mut round = b.clone();
        let at = parse(&b).unwrap()[1].tables[0];
        let next = (at.0 + at.1 - 4) as usize;
        let head: [u8; 4] = b[4..8].try_into().unwrap();
        round[next..next + 4].copy_from_slice(&head);
        assert!(parse(&round).is_err());
    }

    #[test]
    fn dng_keeps_what_raw_converters_need() {
        let base = sample();
        let old = parse(&base).unwrap();
        let mut y = old[0].clone();
        let keep = [
            Exif::bytes(0xC612, 1, vec![1, 4, 0, 0]),
            Exif::ascii(0xC614, "ExampleCam EC-100"),
            y.rationals(0xC621, &[(1, 2), (3, 4), (5, 6)]),
            y.rationals(0xC628, &[(1, 2), (1, 1), (2, 3)]),
            y.long(0xCD30, 5),
        ];
        for e in &keep {
            y.set(IfdKind::Ifd0, e.clone());
        }
        y.set(IfdKind::Ifd0, Exif::ascii(0xC62F, "DNG-SERIAL-77"));
        y.set(IfdKind::Ifd0, Exif::ascii(0xC68B, "IMG_0042_ORIG.CR2"));
        let b = write_appended(&base, &old, &[y]);
        let t = Tmp::new("tiff-dng");
        let src = t.file("a.dng", &b);
        let ex = read(&src).unwrap();
        assert_eq!(value(&ex, "exif:0xC62F"), Some("DNG-SERIAL-77"));
        assert!(ex
            .fields
            .iter()
            .any(|f| f.id == "exif:0xC614" && !f.removable));
        let dst = t.path("b.dng");
        clean(&src, &dst, &CleanOptions::everything()).unwrap();
        let c = std::fs::read(&dst).unwrap();
        let z = parse(&c).unwrap().remove(0);
        for e in &keep {
            assert_eq!(
                z.find(IfdKind::Ifd0, e.tag).unwrap().data,
                e.data,
                "{:x}",
                e.tag
            );
        }
        assert!(!c
            .windows(10)
            .any(|w| w == b"DNG-SERIAL" || w == b"IMG_0042_O"));
        let ex = read(&dst).unwrap();
        assert!(!has(&ex, "exif:0x0110") && ex.gps.is_none());
        assert_eq!(strips(&b), strips(&c));
    }

    #[test]
    fn camera_makers_raw_files_are_never_written() {
        let t = Tmp::new("tiff-raw");
        let b = sample();
        let mut cr2 = b.clone();
        cr2[8..10].copy_from_slice(b"CR");
        for (name, bytes) in [("a.nef", &b), ("a.ARW", &b), ("renamed.tif", &cr2)] {
            let src = t.file(name, bytes);
            let ex = read(&src).unwrap();
            assert_eq!(value(&ex, "exif:0x0110"), Some(s::MODEL));
            assert!(ex.editable.is_empty());
            let dst = t.path("out");
            let e = clean(&src, &dst, &CleanOptions::everything()).unwrap_err();
            assert!(e.contains("camera raw"));
            assert!(edit(&src, &dst, &[Edit::set(EditKey::Title, "x")]).is_err());
            assert!(!dst.exists());
        }
    }

    #[test]
    fn damaged_input_does_not_panic() {
        robustness("tiff-bad", &sample(), "tif", read, clean);
    }
}
