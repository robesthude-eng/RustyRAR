<p align="center"><img src=".github/assets/logo.png" width="104" alt="RustyRAR logo"></p>

<h1 align="center">RustyRAR</h1>

<p align="center"><b>A fast, memory-safe archive manager for Windows and Linux.</b><br>
Written in Rust. <a href="#building-from-source">Build from source</a>.</p>

<p align="center">
  <a href="https://github.com/robesthude-eng/RustyRAR/actions/workflows/rar-ci.yml"><img src="https://github.com/robesthude-eng/RustyRAR/actions/workflows/rar-ci.yml/badge.svg" alt="RAR CI status"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-9a3412" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Rust-egui-9a3412" alt="Built with Rust and egui">
  <img src="https://img.shields.io/badge/license-MIT-9a3412" alt="MIT license">
</p>

<p align="center">
  <img src=".github/assets/hero.png" alt="RustyRAR browsing a ZIP archive with compression ratios, archive scope filters, and action toolbar">
</p>

<div align="center">

### Download

[**Latest release**](https://github.com/robesthude-eng/RustyRAR/releases/latest): a per-user Windows installer (no admin rights), a macOS DMG and `SHA256SUMS.txt`. Releases can lag behind `main`; CI builds of every push are in the [RAR CI workflow](https://github.com/robesthude-eng/RustyRAR/actions/workflows/rar-ci.yml) artifacts.

</div>

> [!IMPORTANT]
> The installer runs per-user without requiring administrator privileges, adds Start Menu shortcuts, registers **"Open with RustyRAR"** in Windows Explorer, and supports **in-app one-click updates**.

<table align="center">
  <tr>
    <td align="center" width="25%"><h3>8+</h3>archive formats<br><sub>ZIP, RAR, 7Z, TAR, GZ, ZST</sub></td>
    <td align="center" width="25%"><h3>1 MB</h3>streaming ZIP I/O<br><sub>+ parallel extraction & multi-threaded Zstd</sub></td>
    <td align="center" width="25%"><h3>AES-256</h3>encrypted archives<br><sub>create & extract safely</sub></td>
    <td align="center" width="25%"><h3>0</h3>ads, popups, or telemetry<br><sub>free and open source</sub></td>
  </tr>
</table>

## Standalone Extraction Box

Right-click any archive in Windows Explorer and choose **Extract Here**, **Extract to Folder**, or **Compress with RustyRAR** to launch a compact, WinRAR-style progress box without opening the full window — complete with **Elapsed time**, **Time left (ETA)**, live **Speed**, **Background**, **Pause / Resume**, and **Cancel**.

<p align="center">
  <img src=".github/assets/extract-box.png" width="44%" alt="RustyRAR standalone compact extraction progress window">
  &nbsp;&nbsp;
  <img src=".github/assets/extract-done.png" width="44%" alt="RustyRAR standalone extraction completed window">
</p>

## Why RustyRAR

- **Clean, non-freezing UI.** Compression, extraction, and integrity checks run off the UI thread with instant **Pause / Resume** and cooperative **Cancel**.
- **Built-in one-click updates.** RustyRAR checks GitHub Releases silently on startup, notifies you in the title bar when a new version is available, and updates itself in-place from **Settings -> Updates**.
- **Supported archives only.** The disk browser hides unrelated files (images, videos, etc.) so folders stay focused on archives you can open and extract.
- **Your files are safe on failure.** Output is written to a temporary file and renamed only after it is complete and its checksums pass. A damaged archive, an error or **Cancel** leaves existing files as they were. **Compress and delete** verifies the archive first. Extraction has limits against archive bombs and keeps the Windows Mark-of-the-Web.
- **Drag and drop.** Drop archives to open them, or files and folders to compress them.
- **Zip-Slip protection.** Every extracted path is strictly sanitized against `..`, drive letters, UNC paths, NUL bytes, Windows reserved device names, and escaping symlinks.
- **Native Windows shell integration.** Reversible per-user (HKCU) right-click menu entries (**Open with RustyRAR**, **Extract Here**, **Extract to Folder**, **Compress with RustyRAR**) plus registration inside Windows' native **Open with...** dialog.

## Supported Formats

| Format | Browse | Extract | Create | AES-256 Encryption |
| --- | :---: | :---: | :---: | :---: |
| `.zip` | Yes | Yes | Yes | Create & Extract |
| `.7z` | Yes | Yes | Yes | Create & Extract |
| `.rar` | Yes | Yes | Yes (RAR5, via `rar-rs`) | Create & Extract (password, encrypted names, multi-volume, recovery record; repair is not in the GUI yet) |
| `.tar` | Yes | Yes | Yes | - |
| `.tar.gz` / `.tgz` | Yes | Yes | Yes | - |
| `.tar.zst` / `.tzst` | Yes | Yes | Yes | - |
| `.gz` | Yes | Yes | Yes | - |
| `.zst` | Yes | Yes | Yes | - |

**RAR notes**

- RAR creation uses the pure-Rust [`rar-rs`](https://crates.io/crates/rar-rs) crate (BSD-2-Clause). It does not use UnRAR source code and does not embed `Rar.exe`. Options: level 0–5, solid mode, password, header encryption, volume size, and recovery-record percent. Reading uses the UnRAR library through `unrar_sys`.
- RAR4 creation: the library writer is covered by a test, but RustyRAR does not offer RAR4 in its UI or CLI. New archives are RAR5.
- Compatibility of created archives with WinRAR has not been tested. Verified: reading them through `unrar_sys` (UnRAR code) and `libarchive`.
- If `rar-rs` is missing from the build, RAR creation returns a clear error. The app does not fall back to an external `Rar.exe`.
- RAR and WinRAR are trademarks of RARLAB. RustyRAR is not affiliated with or endorsed by RARLAB. Third-party licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Speed and limits

- ZIP compresses small files (up to 32 MB each) on all cores. A single large file uses one core.
- 7z uses up to 8 threads and solid blocks of up to 64 MB.
- RAR **Fast** and **Normal** use all cores, but in this mode `rar-rs` packs Normal about as tightly as Fast. **Maximum** (or `--threads 1`) packs tighter and is much slower, roughly 1 MB/s.
- File times and Unix permissions are restored on extraction. NTFS permissions, alternate data streams and symbolic links are not stored.
- Adding and deleting entries works for ZIP only.

## Desktop vs CLI

Both executables share the same Rust engine (`rustyrar-core`):

- **`rustyrar-desktop.exe`** — Native egui archive explorer with drag-and-drop, standalone extraction box, themes, and built-in updater. Source: `crates/rustyrar-native`.
- **`rustyrar.exe`** — Fast, zero-dependency terminal CLI for scripts and automation.

```powershell
rustyrar.exe list bundle.zip
rustyrar.exe create backup.zip .\folder --level maximum --password "secret"
rustyrar.exe extract bundle.7z --to-folder
rustyrar.exe extract bundle.rar --here
rustyrar.exe test bundle.zip

# Existing files are never replaced unless you say so
rustyrar.exe extract bundle.zip --skip-existing   # or --rename, --overwrite

# Change a ZIP without recompressing what is already in it
rustyrar.exe add bundle.zip notes.txt
rustyrar.exe delete bundle.zip folder/old.log

# Keeps the password out of the process list
$env:RUSTYRAR_PASSWORD = "secret"; rustyrar.exe extract secret.7z
```

Ctrl+C cancels cleanly: no temporary files are left and existing files stay as they were.

## Releases

A push to `main` does not publish anything. To release, run the **Bump Version** workflow (it raises the version, tags it and starts **Release**), or push a `v*` tag yourself.

## Workspace Layout

```text
crates/rustyrar-core   Standalone Rust archive, encryption & security engine
crates/rustyrar-cli    Standalone command-line tool (rustyrar.exe)
crates/rustyrar-native  Native egui GUI that releases ship (separate Cargo workspace)
desktop/               Older Tauri v2 + React GUI (not shipped in releases)
scripts/               NSIS Windows installer & HKCU context menu scripts
design-system/         Color, spacing, and typography tokens
docs/                  Brand guidelines
```

## Building from Source

### Linux

The native desktop app uses eframe on Wayland or X11. It has its own Cargo
workspace. Build it from the repository root with stable Rust, a C/C++ toolchain,
pkg-config and the development files for bzip2 and xkbcommon. At runtime use
an OpenGL driver and xdg-desktop-portal with a file chooser backend (e.g.
xdg-desktop-portal-kde on Plasma). Windows Explorer integration and the Windows
installer updater are unavailable on Linux.

```sh
cargo build --release --locked --manifest-path crates/rustyrar-native/Cargo.toml
cargo build --release --locked -p rustyrar-cli
crates/rustyrar-native/target/release/rustyrar-desktop
```

For optional desktop integration, ensure `~/.local/bin` is on your desktop
session's PATH. These commands add a launcher and an **Open With** entry.

```sh
install -Dm755 crates/rustyrar-native/target/release/rustyrar-desktop ~/.local/bin/rustyrar-desktop
install -Dm755 target/release/rustyrar ~/.local/bin/rustyrar
install -Dm644 desktop/src-tauri/icons/128x128.png ~/.local/share/icons/hicolor/128x128/apps/dev.rustyrar.app.png
install -Dm644 scripts/dev.rustyrar.app.desktop ~/.local/share/applications/dev.rustyrar.app.desktop
update-desktop-database ~/.local/share/applications
```

Run the core tests and, in a graphical session, the native ZIP round-trip test.
The latter opens and closes two progress windows.

```sh
cargo test --locked -p rustyrar-core -p rustyrar-cli
cargo test --release --locked --manifest-path crates/rustyrar-native/Cargo.toml --test linux -- --ignored
```

### Windows

Requires Windows 10/11, Rust (stable), and optionally NSIS 3.x for the installer:

```powershell
cargo test -p rustyrar-core -p rustyrar-cli
cargo build --release -p rustyrar-cli
cargo build --release --manifest-path crates/rustyrar-native/Cargo.toml
copy crates\rustyrar-native\target\release\rustyrar-desktop.exe target\release\
makensis scripts\installer.nsi
```

Builds made with the GNU toolchain (`x86_64-pc-windows-gnu`) may need
`libwinpthread-1.dll`. The installer script detects this and bundles the DLL.
Copy it from the `bin` folder of the MinGW toolchain you built with to
`target\release` first, or pass its full path:

```powershell
makensis "/DWINPTHREAD_DLL=C:\msys64\ucrt64\bin\libwinpthread-1.dll" scripts\installer.nsi
```

## Privacy

RustyRAR runs 100% offline with zero accounts, analytics, or telemetry. It connects online only to check `github.com/robesthude-eng/RustyRAR/releases/latest` for updates (and to download the installer when you click **Update now**). The updater starts an installer only when its SHA-256 matches the list published with the release.

## Acknowledgements

UI structure, spacing rhythm, and surface tokens are inspired by [Arke](https://github.com/Koimsurai/Arke). Built with Rust, egui, `zip`, `flate2`, `tar`, `sevenz-rust2`, `zstd`, `unrar_sys`, `rar-rs`, and `rayon`.

## Author & License

- **Author:** [robesthude-eng](https://github.com/robesthude-eng) — [robesthude-eng/RustyRAR](https://github.com/robesthude-eng/RustyRAR)
- **License:** MIT
