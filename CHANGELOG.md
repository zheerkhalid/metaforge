# Changelog

What changed in each version of MetaForge, in plain words.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow [Semantic Versioning](https://semver.org/).

## [1.1.0] - 2026-12-23

### Added

- **GPS tracks in videos.** Action cameras, drones and some phones record positions along the whole video (GoPro, Google camera motion data, drone subtitles), apart from the one place MetaForge already showed. They are now shown as "GPS track", and cleaning blanks them; picture and sound stay as they are. Other sensor data recorded along a video is listed as hidden content.
- **Pictures inside documents.** Photos in Word, Excel, PowerPoint and OpenDocument files keep their own GPS position, camera and dates. MetaForge now shows this and cleans the pictures together with the document.
- Extra pictures stored in a JPEG (portrait and HDR photos) are checked for their own location and names, and cleaned in place.
- Users saved in Excel pivot tables, and data left behind the end of a PNG (which can be part of the picture before it was cropped), are shown and removed.

### Fixed

- **DNG raw photos could be ruined** by "Remove everything", which also removed the colour data that raw programs need. That data now stays. The camera makers' own raw files (NEF, CR2, ARW and others) are shown but never changed.
- A PNG, WebP or GIF that was cut short (an unfinished download, for example) lost the rest of its picture when cleaned or edited. Such files are now refused and left as they are.
- One damaged file could close MetaForge in the middle of a batch. Now only that file fails.
- Replacing an original writes the new file fully to the disk first, so a power cut cannot leave an empty file.
- Ogg and Opus files were always reported as "not fully cleaned".
- The number of tracks ("3/12") was missing from the track field of FLAC, Ogg, Opus and WAV files, so editing the field could lose it.
- All pages of a multi-page TIFF are shown and cleaned, not only the first.
- Selecting several files in Explorer and choosing "Clean metadata with MetaForge" could leave some of them out of the clean dialog.
- Right-click actions in the list worked on the ticked files even when another file was clicked.
- Cleaning or editing copies of read-only music and video files failed. Replacing a read-only original now says why it is not possible.
- File times were one hour off for dates in the other half of the year (summer time).
- Editing kept the camera's maker note at a different place, so some programs could no longer read it; old IPTC text with accents could be garbled by an edit.
- Previews of photos taken upright are no longer shown sideways.
- Renaming only the capitals of a name works. Names that Windows does not allow are avoided, and a suffix with characters such as "/" no longer creates folders.
- Folders: linked folders are not followed any more (they could lead round in circles), and Office's `~$` lock files are skipped.
- Settings: a damaged settings file is kept as `settings.damaged.json` instead of being overwritten.
- Starting MetaForge again brings the open window to the front, also without files. Closing the window during a clean first finishes the current file.
- Command line: missing files, misspelt options and options without a value are now errors with the right exit code; before, they were ignored.

## [1.0.1] - 2026-12-19

### Changed

- Updated dependencies: security fixes. zip 9 (six advisories in ZIP handling), quick-xml 0.41 (slow parsing and unbounded memory on crafted XML in Office, OpenDocument and XMP data), lopdf 0.48 (a deeply nested PDF could crash MetaForge), serde_json, and replacements for yanked crate versions (serde, pin-project-lite, owned_ttf_parser). MetaForge works exactly as before; damaged or cut-off PDFs are still refused rather than repaired.

## [1.0.0] - 2026-11-24

First release.
