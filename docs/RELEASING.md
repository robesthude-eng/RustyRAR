# Releasing

## Once

1. Install [minisign](https://jedisct1.github.io/minisign/) and `gh`.
2. Create the key with a password:
   `minisign -G -p crates/rustyrar-native/minisign.pub -s ~/.minisign/rustyrar.key`
3. Commit `minisign.pub`. Back up the secret key offline. **Never** add it to the
   repository or to GitHub secrets: the signature protects against a stolen
   account only while the key is outside that account. If you lose it, installed
   copies cannot accept updates and users must reinstall by hand.

## Every release

1. Describe the changes under `## [Unreleased]` in `CHANGELOG.md` and commit.
2. `python scripts/release.py 0.5.0`
3. `git push origin main v0.5.0`
4. Wait for the Release workflow. It creates a draft.
5. `scripts/sign-release.sh v0.5.0` (Git Bash on Windows).

The first release requires users of older builds to install it by hand once if
they want signature checking; older updaters only check SHA-256.

## Package managers

Download the `winget-and-scoop-manifests` artifact from the release run.

- winget: add the three YAML files to
  `manifests/r/robesthude-eng/RustyRAR/<version>/` in a pull request to
  `microsoft/winget-pkgs`.
- Scoop: put `rustyrar.json` in your own bucket repository (`bucket/`).
