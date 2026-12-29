# Changelog

## 0.4.31

The first published release since 0.4.22. Please update.

### Important: check RAR archives made by older versions

Versions up to 0.4.30 could write **damaged RAR archives** without reporting an
error. Files of several megabytes are affected. ZIP, 7z and TAR archives are not.

While you still have the original files, test every RAR archive that RustyRAR made:

```
rustyrar test archive.rar
```

If the test fails, create the archive again with this version.

### Changed behaviour

- `rustyrar create` no longer replaces an existing archive. Add `--overwrite` in scripts that need it.
- Extraction asks before it replaces existing files.

### Fixed

- Damaged RAR output. Every new RAR archive is now verified.
- Several cases of data loss around overwrite, cancel and "compress and delete".
- Modification times and the executable bit are kept on extraction.
- Cyrillic and other non-ASCII names in RAR (Linux, macOS) and CP866 names in ZIP.
- Dates in 7z listings are shown as dates.

### Added

- Open archives inside archives, folder tree, new icons.
- Updates are verified against the SHA-256 list of the release.

### Security and maintenance

- 7z support moved to `sevenz-rust2`, because `sevenz-rust` is unmaintained and has
  an open path traversal advisory (RUSTSEC-2026-0245).
- Faster ZIP and 7z. Updated dependencies.
