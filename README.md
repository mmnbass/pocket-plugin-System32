# Sega System 32 ROMs (plugin for pupdate and Pocket Sync)

Builds the ROM images for the [Sega System 32 core for Analogue Pocket](https://github.com/mmnbass/openfpga-System32)
(`mmnbass.System32`) from your own MAME ROM sets, directly on the SD card:

- **Golden Axe: The Revenge of Death Adder** (US, MAME set `ga2u`)
- **Spider-Man: The Video Game** (World, MAME set `spidman`)

It does the same job as the core's `build_roms.py`, with the same checks and byte-for-byte the same images, without needing
Python or a terminal.

- **No ROM data is included,** and none is downloaded: the plugin makes no network requests (it declares no network hosts).
- **It reads and writes only in `Assets/segas32/common`** on the SD card, and writes only the eight image files
  (`ga2u_main.bin` ... `spidman_sound.bin`).
- **Every part and every image is checked:** each part is found by its CRC32 and its size is checked, and each finished image must
  match the SHA-256 of the image tested on hardware. Nothing is written for a game unless all four of its images are correct.
- **Your files are safe:** an image that is already correct is left alone, and a different file with the same name is replaced only
  if you say so. Each image is written to a temporary file and checked; only when all of a game's temporary files are correct are
  they renamed into place, one file at a time. A file is therefore never half-written: it is either as it was or the complete
  verified image. The four files are not replaced as a single transaction, though. If a run is interrupted while it is renaming, some
  of a game's images may already be new and others not yet; running the plugin again removes any leftover temporary files and
  completes the rest.

## What comes from where

| Files | Supplied by |
| --- | --- |
| `ga2u.zip`, `spidman.zip` (your own MAME ROM sets) | **you** |
| The core, the game entries (`Assets/segas32/mmnbass.System32/*.json`) and the configuration files `ga2u_u1cfg.bin` and `spidman_u1cfg.bin` in `Assets/segas32/common` | **the core's release zip** |
| The eight ROM images `ga2u_main.bin` ... `spidman_sound.bin` in `Assets/segas32/common` | **this plugin** |

The plugin creates only the eight ROM images. It does not install the core, and it never creates, changes or restores the
configuration files. If they are missing, the core reports "No File for Configuration ID": merge the core's release zip onto the
SD card again. When clearing out old images, delete only the eight `.bin` image files, not everything in `Assets/segas32/common`.

## Using it

1. **Install the core** if you haven't: merge the core's release zip onto the SD card (see the core's README). This also puts the
   configuration files in place.
2. **Copy your own MAME ROM set zips** into `Assets/segas32/common` on the SD card. No ROMs are included with the plugin or the core.
   - `ga2u.zip` and/or `spidman.zip`;
   - a **split** `ga2u` set also needs its parent `ga2.zip`; merged and non-merged sets work as they are.
3. **Install and run the plugin:**
   - **pupdate:** in the **Plugins** menu choose **Browse plugin catalog...** and pick **Sega System 32 ROMs**, or choose
     **Install from GitHub...** and enter `mmnbass/pocket-plugin-System32` (from the command line:
     `pupdate plugins --install mmnbass/pocket-plugin-System32`). Then run **Sega System 32 ROMs** from the Plugins menu.
   - **Pocket Sync:** open **Plugins**, choose **Add Plugin**, enter `https://github.com/mmnbass/pocket-plugin-System32`, then run it.
4. Read the result. For each game it reports one of these:
   - written and verified;
   - already installed and verified;
   - not built, with the missing or wrong parts listed by name, size and CRC32.
5. **Play:** start Sega System 32 on the Pocket and choose the game.

The zips can stay in `Assets/segas32/common` or be deleted afterwards; the core does not read them.

If a file with an image's name is already there but differs from the verified image, the plugin asks before replacing it. In an
unattended pupdate run (`update -y`) that question is answered with Cancel, so nothing is replaced.

## Building and testing (developers)

Rust with the `wasm32-wasip1` target:

```
cargo build -p system32-roms --release --target wasm32-wasip1    # -> target/wasm32-wasip1/release/plugin.wasm
```

A release contains `plugin.wasm` and `plugin.json` (the pocket-plugin convention); the release title is the version.

Tests (`S32_BUILD_ROMS` = path of the core's released `build_roms.py`, the reference implementation):

```
S32_BUILD_ROMS=/path/to/build_roms.py cargo test -p system32-roms
```

- `tests/reference.rs`: the plugin's tables equal `build_roms.py`'s `GAMES`, and its image assembly equals `build_roms.py`'s own
  `build()` byte for byte on random part data (no ROM data needed).
- `tests/safety.rs`: existing files, refusal and replacement, simulated crashes at every write step and recovery, write failures,
  folders and links in place of files, which zip files are read, unreadable zips and corrupt entries, and that nothing outside
  `Assets/segas32/common` changes.
- `e2e/`: runs the built `plugin.wasm` in the Extism host runtime, set up the way pupdate and Pocket Sync set up plugins, on fake SD
  cards made from your own MAME sets. It checks the images against the hardware-tested images and against `build_roms.py`'s output for
  the same zips: `cargo run -p e2e --release -- target/wasm32-wasip1/release/plugin.wasm <config.json>` (see `e2e/src/main.rs` for
  the private config file). ROM data never goes into this repository.

## Licence

GPL-3.0-or-later (`LICENSE`), like the core. The Rust dependencies compiled into the plugin (`extism-pdk`, `zip`, `flate2`,
`crc32fast`, `sha2`, `serde`, `serde_json` and theirs, pinned in `Cargo.lock`) are under permissive licences compatible with it: MIT,
Apache-2.0, BSD-3-Clause and Zlib.

`logo.png` is the core's own menu icon (`icon.bin` of `mmnbass.System32` 0.1.0, an original design), shown by Pocket Sync.
