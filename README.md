# Sega System 32 ROMs (plugin for pupdate and Pocket Sync)

Builds the ROM images for the [Sega System 32 core for Analogue Pocket](https://github.com/mmnbass/openfpga-System32)
(`mmnbass.System32`) from your own MAME ROM sets, directly on the SD card.

## Supported sets

| Game | Version | MAME set | Its parent (for a split set) |
| --- | --- | --- | --- |
| Golden Axe: The Revenge of Death Adder | World, Rev B | `ga2` | (is the parent) |
| Golden Axe: The Revenge of Death Adder | US, Rev A | `ga2u` | `ga2` |
| Golden Axe: The Revenge of Death Adder | Japan | `ga2j` | `ga2` |
| Spider-Man: The Videogame | World | `spidman` | (is the parent) |
| Spider-Man: The Videogame | US, Rev A | `spidmanu` | `spidman` |
| Spider-Man: The Videogame | Japan | `spidmanj` | `spidman` |
| SegaSonic The Hedgehog | Japan, rev. C | `sonic` | (is the parent) |

Merged, split and non-merged sets all work. A **split** regional set contains only its own program ROMs, so it also needs its
parent's zip (`ga2.zip` or `spidman.zip`) next to it. Give the plugin your own MAME sets as they are; every ROM part is found by its
CRC32, whatever its file is called. A set whose zips are not on the card is simply not mentioned.

The SegaSonic prototype (`sonicp`) is not supported by this version: the plugin recognises it, says so, and writes nothing for it.

It does the same job as the core's `build_roms.py`, with the same checks and byte-for-byte the same images, without needing
Python or a terminal.

- **No ROM data is included,** and none is downloaded: the plugin makes no network requests (it declares no network hosts).
- **It reads and writes only in `Assets/segas32/common`** on the SD card, and writes only the core's image files: four per set,
  `<set>_main.bin`, `<set>_tiles.bin`, `<set>_sprites.bin` and `<set>_sound.bin` (for example `ga2u_main.bin`).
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
| The MAME set zips, for example `ga2u.zip`, `spidman.zip`, `sonic.zip` (your own MAME sets) | **you** |
| The core, the game entries (`Assets/segas32/mmnbass.System32/*.json`) and the configuration files (`*_u1cfg.bin`) in `Assets/segas32/common` | **the core's release zip** |
| The ROM images `<set>_main.bin`, `<set>_tiles.bin`, `<set>_sprites.bin`, `<set>_sound.bin` in `Assets/segas32/common` | **this plugin** |

The plugin creates only the ROM images. It does not install the core, and it never creates, changes or restores the
configuration files. If they are missing, the core reports "No File for Configuration ID": merge the core's release zip onto the
SD card again. When clearing out old images, delete only the `<set>_*.bin` image files, not everything in `Assets/segas32/common`.

## Using it

1. **Install the core** if you haven't: merge the core's release zip onto the SD card (see the core's README). This also puts the
   configuration files in place.
2. **Copy your own MAME ROM set zips** into `Assets/segas32/common` on the SD card. No ROMs are included with the plugin or the core.
   - any of the sets in the table above, for example `ga2u.zip`, `spidman.zip`, `sonic.zip`;
   - a **split** regional set also needs its parent's zip (`ga2.zip` or `spidman.zip`); merged and non-merged sets work as they are.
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

Tests (`S32_BUILD_ROMS` = path of the core's `build_roms.py`, the reference implementation, in the version with the regional sets
and SegaSonic):

```
S32_BUILD_ROMS=/path/to/build_roms.py cargo test -p system32-roms
```

- `tests/reference.rs`: the plugin's tables equal `build_roms.py`'s `GAMES` (every set, the gated prototype included), its image
  assembly equals `build_roms.py`'s own `build()` byte for byte on random part data for every set, and each set's "own" parts (which
  decide whether a set that was not supplied is skipped quietly) equal `build_roms.py`'s (no ROM data needed).
- `tests/real_sets.rs`: with `S32_REAL_CONFIG` set to the private e2e config, the plugin's flow on your own MAME sets, each alone and
  all together, against `build_roms.py` and the expected images (without it, the test checks nothing and says so).
- `tests/safety.rs`: existing files, refusal and replacement, simulated crashes at every write step and recovery, write failures,
  folders and links in place of files, which zip files are read, unreadable zips and corrupt entries, that nothing outside
  `Assets/segas32/common` changes, the quiet skip of sets not supplied, and the prototype gate (synthetic parts whose CRC32 is
  forged to the table's; no ROM data).
- `e2e/`: runs the built `plugin.wasm` in the Extism host runtime, set up the way pupdate and Pocket Sync set up plugins, on fake SD
  cards made from your own MAME sets. It checks the images against the hardware-tested images and against `build_roms.py`'s output for
  the same zips: `cargo run -p e2e --release -- target/wasm32-wasip1/release/plugin.wasm <config.json>` (see `e2e/src/main.rs` for
  the private config file). ROM data never goes into this repository.

### The SegaSonic prototype gate

`sonicp` is fully implemented (its table, layouts and the 0xFF fill are checked against `build_roms.py` like every other set) but
excluded by one compile-time constant, `INCLUDE_SONICP` in `src/rom.rs` (default `false`), because it does not yet run on hardware.
To include it: set the constant to `true`; the native tests follow the constant on their own; in `e2e/src/main.rs` the `sonicp` cases
(t18b, t19) expect the gated behaviour and must then expect its four images instead; add `sonicp` to the README's table. It has no
hardware-tested SHA-256, so (as in `build_roms.py`) its images are checked against the SHA-256 of the images just built, and the
plugin says so.

## Licence

GPL-3.0-or-later (`LICENSE`), like the core. The Rust dependencies compiled into the plugin (`extism-pdk`, `zip`, `flate2`,
`crc32fast`, `sha2`, `serde`, `serde_json` and theirs, pinned in `Cargo.lock`) are under permissive licences compatible with it: MIT,
Apache-2.0, BSD-3-Clause and Zlib.

`logo.png` is the core's own menu icon (`icon.bin` of `mmnbass.System32` 0.1.0, an original design), shown by Pocket Sync.
