# Changelog

What changed in each version of MetaForge, in plain words.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow [Semantic Versioning](https://semver.org/).

## [1.0.1] - 2026-12-19

### Changed

- Updated dependencies: security fixes. zip 9 (six advisories in ZIP handling), quick-xml 0.41 (slow parsing and unbounded memory on crafted XML in Office, OpenDocument and XMP data), lopdf 0.48 (a deeply nested PDF could crash MetaForge), serde_json, and replacements for yanked crate versions (serde, pin-project-lite, owned_ttf_parser). MetaForge works exactly as before; damaged or cut-off PDFs are still refused rather than repaired.

## [1.0.0] - 2026-11-24

First release.
