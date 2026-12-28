#!/usr/bin/env python3
"""Write winget and Scoop manifests: packaging.py VERSION SHA256SUMS.txt OUT_DIR"""
import json
import sys
from pathlib import Path

REPO = "https://github.com/robesthude-eng/RustyRAR"
ID = "robesthude-eng.RustyRAR"
DESCRIPTION = "Archive manager for ZIP, 7Z, RAR, TAR and Zstandard"


def main():
    version, sums_file, out_dir = sys.argv[1:]
    sums = {}
    for line in Path(sums_file).read_text().splitlines():
        digest, name = line.split(maxsplit=1)
        sums[name.lstrip("*")] = digest
    setup = f"RustyRAR-v{version}-windows-x64-setup.exe"
    portable = f"RustyRAR-v{version}-windows-x64-portable.zip"
    base = f"{REPO}/releases/download/v{version}"
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)

    head = f"PackageIdentifier: {ID}\nPackageVersion: {version}\n"
    tail = "ManifestVersion: 1.6.0\n"
    (out / f"{ID}.yaml").write_text(
        head + "DefaultLocale: en-US\nManifestType: version\n" + tail)
    (out / f"{ID}.installer.yaml").write_text(
        head
        + "InstallerType: nullsoft\nScope: user\nInstallers:\n"
        + "  - Architecture: x64\n"
        + f"    InstallerUrl: {base}/{setup}\n"
        + f"    InstallerSha256: {sums[setup].upper()}\n"
        + "ManifestType: installer\n" + tail)
    (out / f"{ID}.locale.en-US.yaml").write_text(
        head
        + "PackageLocale: en-US\nPublisher: robesthude-eng\nPackageName: RustyRAR\n"
        + f"PackageUrl: {REPO}\nLicense: MIT\nShortDescription: {DESCRIPTION}\n"
        + "ManifestType: defaultLocale\n" + tail)

    scoop = {
        "version": version,
        "description": DESCRIPTION,
        "homepage": REPO,
        "license": "MIT",
        "architecture": {"64bit": {"url": f"{base}/{portable}", "hash": sums[portable]}},
        "bin": "rustyrar.exe",
        "shortcuts": [["rustyrar-desktop.exe", "RustyRAR"]],
        "checkver": "github",
        "autoupdate": {
            "architecture": {"64bit": {
                "url": f"{REPO}/releases/download/v$version/RustyRAR-v$version-windows-x64-portable.zip"
            }},
            "hash": {"url": "$baseurl/SHA256SUMS.txt"},
        },
    }
    (out / "rustyrar.json").write_text(json.dumps(scoop, indent=4) + "\n")


if __name__ == "__main__":
    main()
