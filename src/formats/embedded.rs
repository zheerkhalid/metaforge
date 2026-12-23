//! Pictures inside documents. Office and LibreOffice keep an inserted photo
//! as it was, with its own GPS position, camera and dates. This module sums
//! those up as fields of the document and cleans the pictures.

use super::{jpeg, png};
use crate::meta::{Category, CleanOptions, Extract, Field, Flag, Result};
use std::collections::BTreeMap;

/// Whether an entry of the package is a picture this module can look into.
pub fn is_picture(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n.contains("/media/") || n.starts_with("pictures/"))
        && [".jpg", ".jpeg", ".jpe", ".jfif", ".png"]
            .iter()
            .any(|e| n.ends_with(e))
}

fn extract(b: &[u8]) -> Result<Extract> {
    if b.starts_with(b"\x89PNG") {
        png::extract_bytes(b)
    } else {
        jpeg::extract_bytes(b)
    }
}

/// The picture without what `opts` removes; `None` when there is nothing to
/// remove (or it is not readable, which the check after cleaning reports).
/// The document places the picture itself, so its orientation always stays.
pub fn clean(b: &[u8], opts: &CleanOptions) -> Option<Vec<u8>> {
    let any = extract(b)
        .ok()?
        .fields
        .iter()
        .any(|f| shown(f) && opts.removes(f.category));
    if !any {
        return None;
    }
    let opts = CleanOptions {
        keep_orientation: true,
        ..*opts
    };
    if b.starts_with(b"\x89PNG") {
        png::clean_bytes(b, &opts).ok()
    } else {
        jpeg::clean_bytes(b, &opts).ok()
    }
}

fn shown(f: &Field) -> bool {
    f.removable && f.category != Category::Technical && !f.value.trim().is_empty()
}

/// Collects what the pictures of one document hold.
#[derive(Default)]
pub struct Pictures {
    found: BTreeMap<Category, (Vec<String>, Option<Flag>)>,
    /// How many pictures hold something.
    count: usize,
}

impl Pictures {
    pub fn add(&mut self, name: &str, bytes: &[u8]) {
        let Ok(x) = extract(bytes) else { return };
        let short = name.rsplit('/').next().unwrap_or(name);
        let mut any = false;
        for f in x.fields.iter().filter(|f| shown(f)) {
            any = true;
            let (list, flag) = self.found.entry(f.category).or_default();
            list.push(format!("{} = {} [{short}]", f.label, f.value));
            // The first flag in badge order speaks for the group.
            *flag = match (*flag, f.flag) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        self.count += any as usize;
    }

    /// One field per group, with ids starting with `prefix`, and a note.
    pub fn finish(self, prefix: &str, ex: &mut Extract) {
        const SHOWN: usize = 12;
        for (cat, (list, flag)) in self.found {
            let mut value = list[..list.len().min(SHOWN)].join("; ");
            if list.len() > SHOWN {
                value.push_str(&format!("; and {} more", list.len() - SHOWN));
            }
            let mut f = Field::new(
                format!("{prefix}:pictures:{}", cat.key()),
                format!("Pictures: {}", cat.title().to_lowercase()),
                value,
                cat,
                "Pictures in the document",
            );
            f.flag = flag;
            ex.fields.push(f);
        }
        if self.count > 0 {
            ex.notes.push(format!(
                "{} in this document {} its own hidden information (such as where a photo was taken). Cleaning removes it from the pictures too.",
                if self.count == 1 { "1 picture".to_string() } else { format!("{} pictures", self.count) },
                if self.count == 1 { "has" } else { "have" }
            ));
        }
    }
}
