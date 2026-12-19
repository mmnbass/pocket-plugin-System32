# Sega System 32 ROMs (plugin for pupdate and Pocket Sync)

[![Support on Ko-fi](https://img.shields.io/badge/Ko--fi-support%20this%20project-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/mmnbass)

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
| SegaSonic the Hedgehog (English Restoration), and (English Restoration, SatAM Robotnik) | made from `sonic` (see below) | `sonic` | (is the parent) |
| SegaSonic The Hedgehog | Japan, prototype | `sonicp` | (its own set) |
| Alien3: The Gun | World | `alien3` | (is the parent) |
| Alien3: The Gun | US, Rev A | `alien3u` | `alien3` |
| Alien3: The Gun | Japan | `alien3j` | `alien3` |
| Super Visual Football: European Sega Cup | Rev A | `svf` | (is the parent) |
| Super Visual Football: European Sega Cup | original | `svfo` | `svf` |
| Super Visual Soccer: Sega Cup | US, Rev A | `svs` | `svf` |
| The J.League 1994 | Japan, Rev A | `jleague` | `svf` |
| The J.League 1994 | Japan | `jleagueo` | `svf` |
| Dark Edge | World | `darkedge` | (is the parent) |
| Dark Edge | Japan | `darkedgej` | `darkedge` |
| Burning Rival | World | `brival` | (is the parent) |
| Burning Rival | Japan | `brivalj` | `brival` |
| Dragon Ball Z: V.R. V.S. | Japan, Rev A | `dbzvrvs` | (its own set) |

Since 0.4.0 the plugin also builds the last ten sets of the table (Super Visual Football / Soccer, The J.League 1994, Dark Edge,
Burning Rival and Dragon Ball Z: V.R. V.S.), which core 0.4.0 runs. Their images go into the same folder, `Assets/segas32/common`,
with the same file names as the other sets'.

Merged, split and non-merged sets all work. A **split** regional set contains only its own program ROMs, so it also needs its
parent's zip (`ga2.zip`, `spidman.zip`, `alien3.zip`, `svf.zip`, `darkedge.zip` or `brival.zip`) next to it. Give the plugin your own MAME sets as they are; every ROM part is found by its
CRC32, whatever its file is called. A set whose zips are not on the card is simply not mentioned.

It does the same job as the core's `build_roms.py`, with the same checks and byte-for-byte the same images, without needing
Python or a terminal.

- **No ROM data is included,** and none is downloaded: the plugin makes no network requests (it declares no network hosts).
- **It reads and writes only in `Assets/segas32/common`** on the SD card (never in `Saves/`), and writes only the core's image
  files: four per set, `<set>_main.bin`, `<set>_tiles.bin`, `<set>_sprites.bin` and `<set>_sound.bin` (for example
  `ga2u_main.bin`), and for an Alien3 set also its factory EEPROM file `<set>_eeprom.bin` (see below).
- **Every part and every image is checked:** each part is found by its CRC32 and its size is checked, and each finished image must
  match the SHA-256 of the image tested on hardware. Nothing is written for a game unless all four of its images are correct.
- **Your files are safe:** an image that is already correct is left alone, and a different file with the same name is replaced only
  if you say so. Each image is written to a temporary file and checked; only when all of a game's temporary files are correct are
  they renamed into place, one file at a time. A file is therefore never half-written: it is either as it was or the complete
  verified image. The four files are not replaced as a single transaction, though. If a run is interrupted while it is renaming, some
  of a game's images may already be new and others not yet; running the plugin again removes any leftover temporary files and
  completes the rest.

### The factory EEPROM file of the Alien3 sets (since 0.3.0)

Alien3: The Gun keeps its settings and gun calibration in an EEPROM. MAME's sets contain the factory EEPROM of a calibrated board
(`93c45_eeprom.ic76`, 128 bytes, CRC32 `6e1d9df3`, the same in all three sets). After a set's four images are in place, the plugin
writes it as `<set>_eeprom.bin` (for example `alien3u_eeprom.bin`), exactly as `build_roms.py` does:

- the dump must be exactly 128 bytes; the two bytes of every 16-bit word are swapped (MAME's big-endian dump into the core's word
  order), and the result must match the SHA-256 of the file tested on hardware; otherwise nothing is written for it and the plugin
  says why;
- if the dump is not in your zips, the plugin says so and writes no EEPROM file. That is not an error: a new installation then
  starts like a board with an erased EEPROM (calibrate the guns in the operator menu's GUN ADJUSTMENT);
- a file of that name that is already correct is left alone; a different one is replaced only if you say so (the same question as
  for the images; unattended, it is kept). If one of the set's images differs and you keep it, nothing of that set is written, the
  EEPROM file neither.

The core uses this file only while the set has no save of its own: once you have played, the save in `Saves/` takes precedence. The
plugin never reads, writes or deletes anything in `Saves/`.

## What comes from where

| Files | Supplied by |
| --- | --- |
| The MAME set zips, for example `ga2u.zip`, `spidman.zip`, `sonic.zip`, `alien3.zip`, `svf.zip`, `darkedge.zip` (your own MAME sets) | **you** |
| The core, the game entries (`Assets/segas32/mmnbass.System32/*.json`) and the configuration files (`*_u1cfg.bin`) in `Assets/segas32/common` | **the core's release zip** |
| The ROM images `<set>_main.bin`, `<set>_tiles.bin`, `<set>_sprites.bin`, `<set>_sound.bin` in `Assets/segas32/common`, and the Alien3 sets' factory EEPROM files `<set>_eeprom.bin` | **this plugin** |

The plugin creates only the ROM images. It does not install the core, and it never creates, changes or restores the
configuration files. If they are missing, the core reports "No File for Configuration ID": merge the core's release zip onto the
SD card again. When clearing out old images, delete only a set's four ROM images: `<set>_main.bin` (program ROM image),
`<set>_tiles.bin` (tile ROM image), `<set>_sprites.bin` (sprite ROM image) and `<set>_sound.bin` (sound ROM image), and for an
Alien3 set `<set>_eeprom.bin` (factory EEPROM). Keep its `<set>_u1cfg.bin` configuration file and everything else in
`Assets/segas32/common`.

## Using it

1. **Install the core** if you haven't: merge the core's release zip onto the SD card (see the core's README). This also puts the
   configuration files in place.
2. **Copy your own MAME ROM set zips** into `Assets/segas32/common` on the SD card. No ROMs are included with the plugin or the core.
   - any of the sets in the table above, for example `ga2u.zip`, `spidman.zip`, `sonic.zip`, `alien3.zip`, `svf.zip`, `darkedge.zip`;
   - a **split** regional set also needs its parent's zip (`ga2.zip`, `spidman.zip`, `alien3.zip`, `svf.zip`, `darkedge.zip` or
     `brival.zip`); merged and non-merged sets work as they are.
3. **Install and run the plugin:**
   - **pupdate:** in the **Plugins** menu choose **Install from GitHub...** and enter `mmnbass/pocket-plugin-System32` (from the
     command line: `pupdate plugins --install mmnbass/pocket-plugin-System32`). Then run **Sega System 32 ROMs** from the Plugins
     menu.
   - **Pocket Sync:** open **Plugins**, choose **Add Plugin**, enter `https://github.com/mmnbass/pocket-plugin-System32`, then run it.
4. Read the result. For each game it reports one of these:
   - written and verified;
   - already installed and verified;
   - not built, with the missing or wrong parts listed by name, size and CRC32.
5. **Play:** start Sega System 32 on the Pocket and choose the game.

The zips can stay in `Assets/segas32/common` or be deleted afterwards; the core does not read them.

**Updating from an earlier version:** run the new version the same way. Images that are already in place and correct are left
alone (reported as already installed and verified); only the images that are missing are built, for example those of the sets
added in 0.4.0. Nothing in `Saves/` or `Settings/` is read or changed.

If a file with an image's name (or an Alien3 set's `<set>_eeprom.bin`) is already there but differs from the verified file, the
plugin asks before replacing it. In an unattended pupdate run (`update -y`) that question is answered with Cancel, so nothing is
replaced.

## Building and testing (developers)

Rust with the `wasm32-wasip1` target:

```
cargo build -p system32-roms --release --target wasm32-wasip1    # -> target/wasm32-wasip1/release/plugin.wasm
```

A release contains `plugin.wasm` and `plugin.json` (the pocket-plugin convention; pupdate and Pocket Sync download these two by
name) and `THIRD_PARTY_NOTICES.txt`; the release title is the version. Release assets are made only with

```
tools/build_release.sh <commit> <outdir>
```

which builds the committed source of `<commit>` in a fresh directory with `--locked` and Rust path remapping (no path of the
build machine ends up in `plugin.wasm`; the result does not depend on where it is built), checks that `THIRD_PARTY_NOTICES.txt` is
current (`tools/gen_notices.py --check`), scans the assets for the build machine's identity and local paths
(`tools/privacy_scan.py`; any finding fails the build) and writes `SHA256SUMS`. A plain `cargo build` is for development only.
After a dependency change, regenerate the notices with `python3 tools/gen_notices.py` and commit them.

Tests (`S32_BUILD_ROMS` = path of the core's `build_roms.py`, the reference implementation, in the version of core 0.4.1 with all
21 sets):

```
S32_BUILD_ROMS=/path/to/build_roms.py cargo test -p system32-roms
```

- `tests/reference.rs`: the plugin's tables equal `build_roms.py`'s `GAMES` (all 21 sets, the prototype included, and the Alien3
  sets' factory EEPROM entries), its image assembly equals `build_roms.py`'s own `build()` byte for byte on random part data for
  every set, its EEPROM word swap equals `build_roms.py`'s own `main()` on a synthetic dump, and each set's "own" parts (which decide
  whether a set that was not supplied is skipped quietly) equal `build_roms.py`'s (no ROM data needed).
- `tests/real_sets.rs`: with `S32_REAL_CONFIG` set to the private e2e config, the plugin's flow on your own MAME sets, each alone and
  all together (a split set together with its parent), against `build_roms.py` and the expected images (without it, the test
  checks nothing and says so).
- `tests/safety.rs`: existing files, refusal and replacement, simulated crashes at every write step and recovery, write failures,
  folders and links in place of files, which zip files are read, unreadable zips and corrupt entries, that nothing outside
  `Assets/segas32/common` changes, the quiet skip of sets not supplied, that forged prototype and Alien3 parts (synthetic data whose
  CRC32 is forged to the table's; no ROM data) are refused by the tested SHA-256, in the plugin and in `build_roms.py`, and the
  factory EEPROM file on a synthetic set: written word-swapped, a missing dump (a note, not a failure), an existing file kept or
  replaced, a dump of the wrong size or hash refused, links in its place and `Saves/` never touched.
- `e2e/`: runs the built `plugin.wasm` in the Extism host runtime, set up the way pupdate and Pocket Sync set up plugins, on fake SD
  cards made from your own MAME sets. It checks the images against the hardware-tested images and against `build_roms.py`'s output for
  the same zips: `cargo run -p e2e --bin e2e --release -- target/wasm32-wasip1/release/plugin.wasm <config.json>` (see `e2e/src/main.rs` for
  the private config file); this includes an upgrade from 0.3.0 (a card that already holds the 0.3.0 sets' images: they are left
  untouched, contents and modification times, and only the new sets are written). ROM data never goes into this repository.

The tables of the sets added in 0.4.0 (`src/sets_040.rs`) are generated from `build_roms.py`, never typed by hand:
`python3 tools/gen_sets.py /path/to/build_roms.py src/sets_040.rs` (add `--check` to confirm the committed file is current).

### SegaSonic the Hedgehog English Restoration (since 0.4.1)

From a complete `sonic` set the plugin also writes `sonic_en_main.bin` and `sonic_enr_main.bin`, the program images of the core's
two English Restoration entries: the Japanese rev. C program with its unused English dialogue (and, in the second, the Western
Robotnik graphics) switched on, following the research of Ryou (see Credits). They are restored localization variants, not dumps of
an official international release. They are made only from the hardware-tested rev. C image, checked against their own SHA-256,
and written together with the set's other images. The other images of both entries are sonic's, so the original Japanese voice
audio is retained. No edit touches Sonic, Ray or Mighty, their animations or the gameplay; the second entry shows Robotnik instead
of Eggman (graphics, and the name in one line). Running the plugin with the complete `sonic` zip adds these two images and keeps
every verified image already in place (it also builds any other missing image it can from the zips present); on a card holding
every verified v0.4.0 image, only these two are written.

### The SegaSonic prototype

`sonicp` is built since 0.2.0 (core 0.2.0 runs it on hardware); its four images are checked against the hardware-tested SHA-256
like every other set. The compile-time constant `INCLUDE_SONICP` in `src/rom.rs` (now `true`) can gate it again: the plugin then
recognises the set, says it is not supported, and writes nothing for it (the native tests follow the constant).

## Support

This plugin, like the Sega System 32 core, is free and open source, and always will be. If you enjoy it and would like to support its development, you can do so on [Ko-fi](https://ko-fi.com/mmnbass). Donations are entirely optional; bug reports and hardware test results are just as welcome.

## Credits

- **SegaSonic the Hedgehog English Restoration:** based on the research of Ryou, published on SUDDEN DESU: "Segasonic the
  Hedgehog - Debug Tools and So Much More" (2020), https://sudden-desu.net/entry/segasonic-the-hedgehog-stage-select-and-debug-tools/. The article
  documents the unused English dialogue and Western Robotnik graphics in the Japanese rev. C program ROM and the program-ROM edits
  that switch them on (its "English Patch" and "Robotnik Patch" MAME cheats). The ROM builder applies those edits to your own rev. C
  image, with one correction of ours (Ray's caged line). The symbol map of cheviman's SegaSonic decompilation
  (https://github.com/cheviman/segasonic-port) was consulted to check coverage. Neither project is affiliated with this one.

## Licence

GPL-3.0-or-later (`LICENSE`), like the core. The Rust dependencies compiled into the plugin (`extism-pdk`, `zip`, `flate2`,
`crc32fast`, `sha2`, `serde`, `serde_json` and theirs, pinned in `Cargo.lock`) are under permissive licences compatible with it: MIT,
Apache-2.0, BSD-3-Clause and Zlib. `THIRD_PARTY_NOTICES.txt` (also a release asset) holds the copyright and licence notices of
everything linked into `plugin.wasm`: those crates, the Rust standard library and wasi-libc (the C runtime of the `wasm32-wasip1`
target; its licence files in `notices/wasi-libc/`).

`logo.png` is the core's own menu icon (`icon.bin` of `mmnbass.System32` 0.1.0, an original design), shown by Pocket Sync.
