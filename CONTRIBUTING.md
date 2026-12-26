# Changing Smooth

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold.

## Building

[Rust](https://rustup.rs) and the Visual Studio C++ build tools are all that is needed.

```
cargo build -p smooth-shell --profile fast     builds in seconds, runs like the release
target\fast\smooth.exe --try                   beside your taskbar, no keys taken
```

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `smooth --restore` brings it back.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `smooth --render home out.png`, dark and light, and once with `pl`, since Polish texts are longer.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; Polish is in `crates/core/src/pl.txt`, one line each. Another language is
  one more such file.
- New dependencies need a reason. There are few on purpose.

## Making a release

1. Write a section `## x.y.z` at the top of [CHANGELOG.md](CHANGELOG.md). It is the text of the release and what people read before they update.
   Use headings, lists and plain sentences.
2. Set the same version in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows.
3. Run `cargo test --workspace --locked` and check the installer with `./package.ps1` in PowerShell 7.
4. Commit the source, version, lockfile and release notes. Push to `main` in `UG88/smooth`.

[Publish Smooth](.github/workflows/release.yml) runs when the root Cargo.toml changes on main.
For a new version it tests the build, verifies the installer and embedded source, creates the version tag, and publishes
`Smooth-Setup.exe`, `SHA256SUMS.txt` and `update.json`. A push with an unchanged version leaves the release alone. To retry a failed
build after fixing it, run **Actions → Publish Smooth → Run workflow** on main.

Verify the [latest release](https://github.com/UG88/smooth/releases/latest) and check **Settings → About** in Smooth.
Automatic checks run every six hours when enabled. The user chooses when to install. Publish fixes under a higher version.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If Smooth ended by itself,
add `%LOCALAPPDATA%\Smooth\crash.txt`.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; everything else is under GPL-3.0.
