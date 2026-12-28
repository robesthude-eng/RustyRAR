#!/usr/bin/env python3
"""Prepare a release: python scripts/release.py 0.5.0

Sets the version, dates the CHANGELOG section, commits and tags.
It does not push. Run it from the repository root with a clean tree.
"""
import datetime
import re
import subprocess
import sys
from pathlib import Path


def edit(path, pattern, replacement):
    file = Path(path)
    text, count = re.subn(pattern, replacement, file.read_text(encoding="utf-8"),
                          count=1, flags=re.M)
    if count != 1:
        sys.exit(f"{path}: pattern {pattern!r} not found")
    file.write_text(text, encoding="utf-8", newline="\n")


def git(*args):
    subprocess.run(["git", *args], check=True)


def main():
    if len(sys.argv) != 2 or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        sys.exit(__doc__)
    version = sys.argv[1]
    if subprocess.check_output(["git", "status", "--porcelain"], text=True).strip():
        sys.exit("commit or stash your changes first")

    today = datetime.date.today().isoformat()
    edit("Cargo.toml", r'^version = "[^"]+"', f'version = "{version}"')
    edit("scripts/installer.nsi", r'!define APP_VERSION "[^"]+"',
         f'!define APP_VERSION "{version}"')
    edit("CHANGELOG.md", r"^## \[Unreleased\]",
         f"## [Unreleased]\n\n## [{version}] - {today}")
    subprocess.run(["cargo", "metadata", "--format-version", "1"],
                   check=True, stdout=subprocess.DEVNULL)

    git("add", "Cargo.toml", "Cargo.lock", "scripts/installer.nsi", "CHANGELOG.md")
    git("commit", "-m", f"release: v{version}")
    git("tag", "-a", f"v{version}", "-m", f"RustyRAR v{version}")
    print(f"\nNow push: git push origin main v{version}")


if __name__ == "__main__":
    main()
