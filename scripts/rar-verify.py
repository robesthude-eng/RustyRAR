#!/usr/bin/env python3
"""Creates RAR archives with the CLI and reads them back with RARLAB UnRAR.

A decoder from a different code path than the writer must return every byte.
Sizes of several megabytes matter: rar-rs wrote damaged data there once, while
all small test files still passed.

Usage: rar-verify.py path/to/rustyrar [path/to/unrar]
"""

import filecmp
import os
import random
import subprocess
import sys
import tempfile

WORDS = b"alpha beta gamma delta archive compress rust data".split()
SIZES_MB = (3, 6, 24)
CONFIGS = (
    ["-l", "fast"],
    ["-l", "normal"],
    ["-l", "maximum"],
    ["-j", "1"],
    ["-l", "maximum", "-j", "1"],
    ["-l", "maximum", "--solid"],
)


def words(size, rng):
    out = bytearray()
    while len(out) < size:
        out += b" ".join(rng.choices(WORDS, k=10000)) + b" "
    return bytes(out[:size])


def mixed(size, rng):
    blocks = [rng.randbytes(rng.randint(100, 70000)) for _ in range(30)]
    out = bytearray()
    while len(out) < size:
        kind = rng.random()
        if kind < 0.45:
            out += rng.choice(blocks)
        elif kind < 0.65:
            out += rng.randbytes(rng.randint(10, 20000))
        elif kind < 0.85:
            out += words(rng.randint(100, 50000), rng)
        else:
            out += bytes([rng.randrange(256)]) * rng.randint(1, 9000)
    return bytes(out[:size])


def main():
    cli = os.path.abspath(sys.argv[1])
    unrar = sys.argv[2] if len(sys.argv) > 2 else "unrar"
    banner = subprocess.run([unrar], capture_output=True, text=True).stdout
    # unrar-free cannot read RAR5 properly and reports good archives as broken.
    if "Alexander Roshal" not in banner:
        sys.exit(f"{unrar} is not RARLAB UnRAR")

    failures = []
    total = 0
    with tempfile.TemporaryDirectory() as tmp:
        for kind in (words, mixed):
            for megabytes in SIZES_MB:
                name = f"{kind.__name__}{megabytes}"
                source = os.path.join(tmp, name)
                with open(source, "wb") as handle:
                    handle.write(kind(megabytes << 20, random.Random(megabytes)))
                for config in CONFIGS:
                    total += 1
                    label = f"{name} {' '.join(config)}"
                    with tempfile.TemporaryDirectory(dir=tmp) as work:
                        archive = os.path.join(work, "a.rar")
                        out = os.path.join(work, "out") + os.sep
                        os.mkdir(out)
                        created = subprocess.run(
                            [cli, "create", archive, source, *config], capture_output=True
                        )
                        if created.returncode != 0:
                            failures.append(f"create failed: {label}")
                            continue
                        read = subprocess.run(
                            [unrar, "x", "-idq", archive, out], capture_output=True
                        )
                        result = os.path.join(out, name)
                        if read.returncode != 0 or not filecmp.cmp(source, result, shallow=False):
                            failures.append(f"damaged archive: {label}")

    for failure in failures:
        print(failure)
    print(f"{len(failures)} bad of {total}")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
