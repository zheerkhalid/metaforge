//! Data tracks that run along with a video: the GPS track of action cameras
//! and drones (GoPro `gpmd`, Google `camm`, DJI subtitles) and other sensor
//! data (Apple `mebx`, ...). This module finds where a track's samples lie in
//! the file and looks for a position in them; `mp4` shows and removes them.

use crate::meta::GeoPoint;

/// The tables of a track that say where its samples are.
#[derive(Default)]
pub struct Tables {
    /// Payloads of `stsc`, `stsz` / `stz2` and `stco` / `co64` (full boxes).
    pub stsc: Vec<u8>,
    pub stsz: Vec<u8>,
    pub compact_sizes: bool,
    pub stco: Vec<u8>,
    pub wide_offsets: bool,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// `(offset, length)` pieces of the file.
pub type Ranges = Vec<(u64, u64)>;

impl Tables {
    /// Where the chunks start.
    pub fn chunks(&self) -> Vec<u64> {
        let width = if self.wide_offsets { 8 } else { 4 };
        self.stco
            .get(8..)
            .unwrap_or(&[])
            .chunks_exact(width)
            .take(be32(&self.stco, 4).unwrap_or(0) as usize)
            .map(|c| c.iter().fold(0u64, |v, &b| (v << 8) | b as u64))
            .collect()
    }

    fn size(&self, i: usize) -> Option<u64> {
        if self.compact_sizes {
            let at = |i: usize| self.stsz.get(12 + i).copied();
            return match self.stsz.get(7)? {
                4 => {
                    at(i / 2).map(|b| u64::from(if i.is_multiple_of(2) { b >> 4 } else { b & 15 }))
                }
                8 => at(i).map(u64::from),
                16 => Some(u64::from(at(i * 2)?) << 8 | u64::from(at(i * 2 + 1)?)),
                _ => None,
            };
        }
        match be32(&self.stsz, 4)? {
            0 => be32(&self.stsz, 12 + i * 4).map(u64::from),
            all => Some(all.into()),
        }
    }

    /// Every sample. `None` when the tables do not fit together.
    pub fn samples(&self) -> Option<Ranges> {
        let total = be32(&self.stsz, 8)? as usize;
        // (first chunk, samples per chunk)
        let runs: Vec<(usize, usize)> = self
            .stsc
            .get(8..)?
            .as_chunks::<12>()
            .0
            .iter()
            .take(be32(&self.stsc, 4)? as usize)
            .filter_map(|e| Some((be32(e, 0)? as usize, be32(e, 4)? as usize)))
            .collect();
        let mut out = Vec::new();
        let mut run = 0;
        for (c, &start) in self.chunks().iter().enumerate() {
            while runs.get(run + 1).is_some_and(|r| r.0 <= c + 1) {
                run += 1;
            }
            let mut at = start;
            for _ in 0..runs.get(run)?.1 {
                if out.len() == total {
                    return Some(out);
                }
                if out.len() > 4_000_000 {
                    return None;
                }
                let n = self.size(out.len())?;
                out.push((at, n));
                at = at.checked_add(n)?;
            }
        }
        (out.len() == total).then_some(out)
    }
}

/// What a track holds besides picture and sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Content {
    /// Positions; the first one when it could be decoded.
    Gps(Option<GeoPoint>),
    Sensors,
    /// Real subtitles, chapters and the like: not metadata.
    Other,
}

/// A usable position (0, 0 is what cameras write without a satellite fix).
fn point(lat: f64, lon: f64) -> Option<GeoPoint> {
    let real = lat.is_finite() && lon.is_finite() && (lat.abs() > 1e-6 || lon.abs() > 1e-6);
    (real && lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some(GeoPoint { lat, lon })
}

fn find(b: &[u8], needle: &[u8]) -> Option<usize> {
    b.windows(needle.len()).position(|w| w == needle)
}

/// The first position in a GoPro sample (`GPS5` or `GPS9` with its `SCAL`).
fn gopro(b: &[u8]) -> Option<GeoPoint> {
    let mut from = 0;
    while let Some(i) = b[from..]
        .windows(4)
        .position(|w| w == b"GPS5" || w == b"GPS9")
    {
        let at = from + i;
        from = at + 4;
        let scale = b[..at].windows(4).rposition(|w| w == b"SCAL");
        let Some(scale) = scale.map(|s| s + 8) else {
            continue;
        };
        let (Some(&size), Some(count)) = (b.get(at + 5), b.get(at + 6..at + 8)) else {
            continue;
        };
        let count = u16::from_be_bytes([count[0], count[1]]) as usize;
        let value = |row: usize, col: usize| -> Option<f64> {
            let v = be32(b, at + 8 + row * size as usize + col * 4)? as i32;
            let s = be32(b, scale + col * 4)? as i32;
            (s != 0).then(|| v as f64 / s as f64)
        };
        for row in 0..count {
            if let Some(p) = value(row, 0)
                .zip(value(row, 1))
                .and_then(|(a, o)| point(a, o))
            {
                return Some(p);
            }
        }
    }
    None
}

/// The position in a Google "camera motion metadata" sample.
fn camm(b: &[u8]) -> Option<GeoPoint> {
    let f64_at = |at: usize| Some(f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
    match b.get(2..4)? {
        [5, 0] => point(f64_at(4)?, f64_at(12)?),
        [6, 0] => point(f64_at(16)?, f64_at(24)?),
        _ => None,
    }
}

/// The number after `word`, as in `[latitude: 36.1901]`.
fn number_after(text: &str, words: &[&str]) -> Option<f64> {
    let at = words.iter().find_map(|w| Some(text.find(w)? + w.len()))?;
    let rest = text[at..].trim_start_matches([' ', ':', '=', '"']);
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Looks for positions in a track. `read` returns a sample's bytes.
pub fn content(
    handler: &[u8; 4],
    codec: &[u8; 4],
    description: &[u8],
    samples: &[(u64, u64)],
    mut read: impl FnMut(u64, u64) -> Option<Vec<u8>>,
) -> Content {
    /// Samples are looked at until a position is found, up to this much.
    const MAX_READ: u64 = 256 << 20;
    match (handler, codec) {
        (b"meta", b"gpmd" | b"camm") => {
            let mut done = 0;
            for &(at, n) in samples {
                let Some(b) = read(at, n) else { continue };
                let p = if codec == b"gpmd" {
                    gopro(&b)
                } else {
                    camm(&b)
                };
                if p.is_some() {
                    return Content::Gps(p);
                }
                done += n;
                if done > MAX_READ {
                    // Not proven to be free of positions.
                    return Content::Gps(None);
                }
            }
            Content::Sensors
        }
        // Undocumented formats that are known to carry positions.
        (b"meta", b"rtmd" | b"djmd") => Content::Gps(None),
        (b"meta", _) => {
            if find(description, b"location").is_some() {
                Content::Gps(None)
            } else {
                Content::Sensors
            }
        }
        // Drones write the flight data as subtitles.
        (b"text" | b"sbtl" | b"subt", _) => {
            for &(at, n) in samples.iter().take(20) {
                let Some(b) = read(at, n.min(8192)) else {
                    continue;
                };
                let text = String::from_utf8_lossy(&b).to_lowercase();
                let lat = number_after(&text, &["latitude"]);
                let lon = number_after(&text, &["longitude", "longtitude"]);
                if let (Some(lat), Some(lon)) = (lat, lon) {
                    return Content::Gps(point(lat, lon));
                }
                if text.contains("gps(") || text.contains("gps:") || text.contains("gps (") {
                    return Content::Gps(None);
                }
            }
            Content::Other
        }
        _ => Content::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    #[test]
    fn samples_follow_the_tables() {
        let mut t = Tables {
            stsc: words(&[0, 2, 1, 2, 1, 3, 1, 1]),
            stsz: words(&[0, 0, 5, 10, 20, 30, 40, 50]),
            stco: words(&[0, 3, 100, 200, 300]),
            ..Tables::default()
        };
        assert_eq!(
            t.samples().unwrap(),
            [(100, 10), (110, 20), (200, 30), (230, 40), (300, 50)]
        );
        // One size for all.
        t.stsz = words(&[0, 7, 5]);
        assert_eq!(t.samples().unwrap()[4], (300, 7));
        // More samples than the chunks hold.
        t.stsz = words(&[0, 7, 6]);
        assert!(t.samples().is_none());
        t.stsz = words(&[0, 0, 5, 1]);
        assert!(t.samples().is_none());
        assert!(Tables::default().samples().is_none());
    }

    #[test]
    fn positions_are_decoded() {
        let klv = |key: &[u8; 4], typ: u8, size: u8, n: u16, data: &[u8]| {
            let mut v = key.to_vec();
            v.extend([typ, size]);
            v.extend(n.to_be_bytes());
            v.extend(data);
            v
        };
        let scale = [10_000_000u32, 10_000_000, 1000, 1000, 100];
        let mut b = klv(b"SCAL", b'l', 4, 5, &words(&scale));
        let mut rows = words(&[0; 5]); // no fix yet
        rows.extend(words(&[361_901_000, 440_091_000, 0, 0, 0]));
        b.extend(klv(b"GPS5", b'l', 20, 2, &rows));
        let p = gopro(&b).unwrap();
        assert!((p.lat - 36.1901).abs() < 1e-6 && (p.lon - 44.0091).abs() < 1e-6);
        assert!(gopro(&b[..40]).is_none());
        assert!(gopro(b"GPS5").is_none());

        let mut c = vec![0, 0, 5, 0];
        for v in [36.1901f64, 44.0091, 400.0] {
            c.extend(v.to_le_bytes());
        }
        assert_eq!(camm(&c).unwrap().lon, 44.0091);
        assert!(camm(&c[..10]).is_none());

        let sub = |text: &str| {
            content(b"sbtl", b"tx3g", b"", &[(0, 9)], |_, _| {
                Some(text.as_bytes().to_vec())
            })
        };
        let drone = "\0\u{20}[iso: 100] [latitude: 36.1901] [longtitude: 44.0091]";
        assert!(matches!(sub(drone), Content::Gps(Some(_))));
        assert_eq!(sub("F/2.8, GPS (44.0091, 36.1901, 19)"), Content::Gps(None));
        assert_eq!(sub("Good morning! What a latitude."), Content::Other);
    }
}
