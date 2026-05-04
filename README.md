# MGR Patcher

A small Windows tool for patching the `800x600` resolution slot in
`METAL GEAR RISING: REVENGEANCE` so that choosing `800x600` in the game's
graphics options launches at a custom resolution instead.

This tool does not include, redistribute, or modify any game assets. You must
own the game and select your local game executable.

![MGR Patcher screenshot](docs/images/screenshot.png)

## What it does

- Finds or lets you browse to `METAL GEAR RISING REVENGEANCE.exe`.
- Creates a `.backup` copy before the first patch.
- Replaces the game's built-in `800x600` option with your selected resolution.
- Verifies the patched bytes after writing.
- Can restore the executable from the `.backup` file.
- Can launch the game after patching.
- After you approve the first Windows warning, removes its own Windows download
  marker so later launches are less likely to warn again.

## How to use

1. Open `mgr-patcher.exe`.
2. Click `Auto-detect Steam`, or click `Browse` and select:
   `METAL GEAR RISING REVENGEANCE.exe`.
3. Pick a resolution from the list, or type a custom width and height.
4. Click `Patch Game`.
5. Click `Launch Game`.
6. In the game's graphics options, choose `800x600`.

The `800x600` menu option is the patched slot. For example, if you patch to
`1920x1080`, choosing `800x600` in-game should launch as `1920x1080`.

To undo the patch, click `Restore Backup`.

## Important notes

- Changing aspect ratio may have visual side effects. The game was not designed
  around every possible resolution.
- `800x600` in this tool restores the original bytes for the patched slot.
- If Steam verifies or updates the game, the executable may be restored and need
  patching again.
- Antivirus or Windows security software may warn about unsigned binaries that
  patch executable files. Only run builds you trust.
- The app only removes the Windows download marker from `mgr-patcher.exe`
  itself. It does not change Windows security settings and does not unblock
  any game files or other downloads.

## Building from source

Requirements:

- Windows
- Rust stable toolchain

```powershell
cargo build --release
```

The release executable will be at:

```text
target/release/mgr-patcher.exe
```

## Validation

Run tests:

```powershell
cargo test
```

Run lint checks:

```powershell
cargo clippy -- -D warnings
```

Validate an existing executable's patch bytes:

```powershell
mgr-patcher.exe --validate "C:\Program Files (x86)\Steam\steamapps\common\METAL GEAR RISING REVENGEANCE\METAL GEAR RISING REVENGEANCE.exe"
```

## Release

Recommended public release flow:

1. Build on GitHub Actions using `windows-latest`.
2. Run `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test`.
3. Build with `cargo build --release`.
4. Zip `target/release/mgr-patcher.exe`.
5. Attach the zip to a GitHub Release tag such as `v0.1.0`.

## License

100% Produced with AI, code RE'd from [MGROverride](https://www.nexusmods.com/metalgearrisingrevengeance/mods/1)
MIT. See [LICENSE](LICENSE).
