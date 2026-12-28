<p align="center">
  <img src=".github/assets/logo.png" alt="RustyRAR logo" width="120">
</p>

# RustyRAR

A free archive manager for Windows, Linux and macOS, written in Rust.
It creates **RAR5** archives without WinRAR, and has no ads or telemetry.

[![CI](https://github.com/robesthude-eng/RustyRAR/actions/workflows/ci.yml/badge.svg)](https://github.com/robesthude-eng/RustyRAR/actions/workflows/ci.yml)
[![Security](https://github.com/robesthude-eng/RustyRAR/actions/workflows/security.yml/badge.svg)](https://github.com/robesthude-eng/RustyRAR/actions/workflows/security.yml)

![RustyRAR browsing an archive](.github/assets/hero.png)

## Download

Get the installer, portable zip or macOS image from
[Releases](https://github.com/robesthude-eng/RustyRAR/releases).
If the page is empty, no release has been published yet: build from source.

| Platform | State |
| --- | --- |
| Windows 10/11 x64 | Installer and portable zip, Explorer context menu, one-click update |
| macOS | DMG with Finder extension; not notarized, so Gatekeeper warns on first start |
| Linux (Wayland, X11) | Build from source |

## Formats

| Format | Browse and extract | Create | Password on create |
| --- | --- | --- | --- |
| ZIP, 7Z | Yes | Yes | AES-256 |
| RAR | Yes | Yes (RAR5) | Yes, including file names |
| TAR, TAR.GZ, TAR.ZST, GZ, ZST | Yes | Yes | No |

RAR notes:

- Creation uses [rar-rs](https://crates.io/crates/rar-rs): levels 0–5, solid
  mode, volumes, recovery record, repair. Reading uses the UnRAR library.
- Created archives are verified with UnRAR and libarchive, not yet with WinRAR.
- RAR and WinRAR are trademarks of RARLAB. This project is not affiliated with it.

## Command line

```
rustyrar list bundle.zip
rustyrar create backup.zip ./folder --level maximum --password "secret"
rustyrar extract bundle.7z --to-folder
rustyrar test bundle.zip
```

## Build from source

You need Rust 1.88 or newer and a C/C++ toolchain. Linux also needs
`pkg-config`, `libxkbcommon-dev`, `libwayland-dev` and `libbz2-dev`, plus OpenGL
and `xdg-desktop-portal` at run time.

```
cargo build --release -p rustyrar-cli -p rustyrar-native
```

The binaries are `target/release/rustyrar` and `target/release/rustyrar-desktop`.
For the Windows installer, then run `makensis scripts\installer.nsi`.
For the macOS app, run `bash macos/build-app.sh`.

Linux desktop entry:

```
install -Dm755 target/release/rustyrar-desktop ~/.local/bin/rustyrar-desktop
install -Dm755 target/release/rustyrar ~/.local/bin/rustyrar
install -Dm644 assets/icons/128x128.png ~/.local/share/icons/hicolor/128x128/apps/dev.rustyrar.app.png
install -Dm644 scripts/dev.rustyrar.app.desktop ~/.local/share/applications/dev.rustyrar.app.desktop
```

## Development

```
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
cargo bench -p rustyrar-core
cargo +nightly fuzz run rar
```

| Path | Content |
| --- | --- |
| `crates/rustyrar-core` | Archive engine and path safety |
| `crates/rustyrar-cli` | Command-line tool |
| `crates/rustyrar-native` | Desktop app (eframe) |
| `fuzz/` | Fuzz targets |

**Translating:** edit a file in `crates/rustyrar-native/locales/`. Keys are the
English text; keep every `{}`. A new language also needs an entry in `src/i18n.rs`.

**Releasing:** see [docs/RELEASING.md](docs/RELEASING.md).

## Security

Extraction rejects `..`, absolute and UNC paths, reserved device names and
escaping symlinks. Updates must carry a valid minisign signature. To check a
download yourself, take the public key from `crates/rustyrar-native/minisign.pub`:

```
minisign -V -p minisign.pub -m SHA256SUMS.txt
sha256sum --check --ignore-missing SHA256SUMS.txt
```

Report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Privacy and license

The app goes online only to check GitHub for updates and to download one.
MIT license. Third-party licenses: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
