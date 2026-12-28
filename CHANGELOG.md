# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Signed updates: the updater verifies a minisign signature over `SHA256SUMS.txt`.
- Fuzz targets for ZIP, 7Z, RAR and TAR, with AddressSanitizer on UnRAR.
- `cargo-deny` checks, format check, MSRV 1.88, code coverage.
- Criterion benchmarks (`cargo bench -p rustyrar-core`).
- Releases from `v*` tags, a Windows portable zip, winget and Scoop manifests.

### Changed
- The native eframe app is the only desktop app and is part of the Cargo workspace.
- Translations moved from Rust source to `crates/rustyrar-native/locales/*.json`.

### Removed
- The Tauri + React (WebView) desktop app.
- The workflow that bumped the version on every push.

### Security
- The updater no longer starts an installer when checksums cannot be downloaded
  or the installer is missing from the list.
- The updater only takes an installer whose name matches the release version.

## [0.4.30]

Last version before releases were tracked here. Earlier history is in `git log`.

### Added
- Opening archives nested inside the open archive, with back navigation.
- Folder tree with expand and collapse.
- New logo and icon set, "Copper" accent color.
