# Third-party notices

RustyRAR uses the third-party crates listed below. Each keeps its own license.
The project's own code is licensed as stated in `LICENSE`.

## 1. rar-rs 0.24.0 — RAR writer (creation) and format support

- Used for: creating `.rar` archives (RAR5 and RAR4 writer) in `rustyrar-core`.
- Source: https://github.com/yjdyamv/rar-rs (crates.io `rar-rs`)
- License: **BSD-2-Clause**

Copyright (c) 2025 librar contributors
Copyright (c) 2026 yjdyamv

```
BSD 2-Clause License

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

rar-rs states in its own NOTICE that it is an independent implementation, not
affiliated with RARLAB, and contains no code from RARLAB's `unrar`. Its NOTICE
also lists third-party portions that keep their own terms: code ported from
`bitplane/rars` (Apache-2.0) and a codec modelled on libarchive's RAR5 reader
(BSD-2-Clause). Those portions are included in the crate and are covered by the
upstream NOTICE file.

## 2. unrar_sys 0.5.8 — RAR reader (extraction, listing, testing, repair reads)

- Used for: reading `.rar` archives in `rustyrar-core` (list, preview, extract, test).
- Source: https://github.com/muja/unrar.rs (crates.io `unrar_sys`)
- License of the Rust bindings: **MIT OR Apache-2.0**

The crate also contains the **UnRAR C++ source code** (`vendor/unrar/`), which it
compiles and links into the program. That source is under the UnRAR license, not
under MIT or Apache-2.0. The UnRAR license terms that apply here:

- Copyright of RAR and UnRAR belongs to Alexander Roshal.
- UnRAR may be used in any software to handle RAR archives, free of charge.
- It **cannot be used to develop a RAR (WinRAR)-compatible archiver** or to
  re-create the RAR compression algorithm.

The UnRAR license requires the following paragraph to be included in the
documentation of any package that distributes the UnRAR source (verbatim):

> UnRAR source code may be used in any software to handle RAR archives without
> limitations free of charge, but cannot be used to develop RAR (WinRAR)
> compatible archiver and to re-create RAR compression algorithm, which is
> proprietary. Distribution of modified UnRAR source code in separate form or as
> a part of other software is permitted, provided that full text of this
> paragraph, starting from "UnRAR source code" words, is included in license, or
> in documentation if license is not available, and in source code comments of
> resulting package.

RustyRAR uses UnRAR **only to read** RAR archives. It does not use UnRAR source
code to write archives. Writing is done by rar-rs (section 1).

Full UnRAR license text: `vendor/unrar/license.txt` in the `unrar_sys-0.5.8` crate.

## 3. Other dependencies

Other crates (`zip`, `sevenz-rust2` (Apache-2.0), `ctrlc`, `tar`, `zstd`, `flate2`, `rayon`, `walkdir`,
`eframe`, `tauri`, and others) are under their own permissive licenses, as shown
in `Cargo.lock` and each crate's metadata. Run `cargo license` or `cargo deny`
for a full list.

## Trademarks

RAR and WinRAR are trademarks of RARLAB. RustyRAR is not affiliated with or
endorsed by RARLAB.
