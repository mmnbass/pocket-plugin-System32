// SPDX-License-Identifier: GPL-3.0-or-later
//! What the plugin does and says, independent of the plugin API (so native tests can drive it with a fake SD card).
//! The SD card is the folder `root` (the hosts mount it as "pocket"); everything read or written is in
//! `root/Assets/segas32/common`, and only the core's own image names, the Alien3 sets' factory EEPROM files `<set>_eeprom.bin` (and
//! their ".tmp" files) are ever written there. Nothing else on the card is read or written: in particular no `Saves/` path (the
//! core itself prefers a set's existing save over its factory EEPROM file).

use crate::rom::{self, Crash, Found, Game, State, WriteError};
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const COMMON: &str = "Assets/segas32/common";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ASK_REPLACE: &str = "replace";
pub const REPLACE: &str = "Replace them";
pub const KEEP: &str = "Keep the existing files";

#[derive(Debug, PartialEq)]
pub enum Reply {
    Choice { name: String, query: String, choices: Vec<String> },
    Exit,
}

/// What happens with a set's factory EEPROM file once its four images are in place (build_roms.py's "eeprom" step).
#[derive(Debug)]
pub enum Eeprom {
    /// the set has none
    None,
    /// its dump was not found in the zips: a note, no file, not an error
    NotFound(String),
    /// its dump is there but wrong (size or SHA-256 of the swapped image): refused, nothing written
    Refused(String),
    /// (file name, image, sha256): verified, to be written
    Ready(String, Vec<u8>, String),
}

pub struct PendingGame {
    pub title: String,
    /// the four images, waiting for the answer; None when they are already in place and only the EEPROM file waits
    pub images: Option<Vec<(String, Vec<u8>, String)>>,
    pub eeprom: Eeprom,
}

pub struct Pending {
    pub dir: PathBuf,
    pub games: Vec<PendingGame>,
}

/// The MAME names of the sets the plugin builds, sorted (as build_roms.py lists them).
fn set_names() -> String {
    let mut ids: Vec<&str> = rom::games().iter().map(|g| g.id).collect();
    ids.sort();
    ids.join(", ")
}

fn help() -> String {
    format!(
        "How to use: copy your MAME ROM set zips into {COMMON} on the SD card (Golden Axe: The Revenge of Death Adder: ga2, ga2u or \
         ga2j; Spider-Man: The Videogame: spidman, spidmanu or spidmanj; SegaSonic The Hedgehog: sonic or sonicp; Alien3: The Gun: \
         alien3, alien3u or alien3j; Super Visual Football / Soccer: svf, svfo or svs; The J.League 1994: jleague or jleagueo; Dark \
         Edge: darkedge or darkedgej; Burning Rival: brival or brivalj; Dragon Ball Z: V.R. V.S.: dbzvrvs; Holosseum: holo; Rad \
         Mobile: radm or radmu; Rad Rally: radr, radru or radrj; Slip Stream: slipstrm or slipstrmh; Arabian Fight: arabfgt, \
         arabfgtu or arabfgtj; OutRunners: orunners, orunnersu or orunnersj; Jurassic Park: jpark, jparkj, jparkja or jparkjc; a \
         split regional set also needs its parent zip, ga2.zip, spidman.zip, alien3.zip, svf.zip, darkedge.zip, brival.zip, \
         radm.zip, radr.zip, slipstrm.zip, arabfgt.zip, orunners.zip or jpark.zip; merged and non-merged sets work too), then run \
         this plugin again. ROMs are not included \
         with the core or this plugin."
    )
}

/// The set's EEPROM step, decided from the scanned parts (build_roms.py: not found = a note; otherwise exactly EEPROM_SIZE bytes,
/// word-swapped, checked against the tested SHA-256).
fn eeprom_plan(g: &Game, found: &HashMap<u32, Found>) -> Eeprom {
    let Some((crc, name, sha)) = g.eeprom else { return Eeprom::None };
    let file = rom::eeprom_name(g.id);
    match found.get(&crc) {
        None => Eeprom::NotFound(format!(
            "  note: {}: the set's factory EEPROM ({name}, CRC32 {crc:08x}) was not found, {file} not written: {}",
            g.id,
            rom::eeprom_missing(g.id).unwrap_or(
                "a new installation then starts like a board with an erased EEPROM (calibrate the guns in the operator menu's GUN ADJUSTMENT)"
            )
        )),
        Some(f) => match rom::eeprom_image(&f.data, &f.source, &file, sha) {
            Ok(img) => Eeprom::Ready(file, img, sha.to_string()),
            Err(e) => Eeprom::Refused(e),
        },
    }
}

/// The EEPROM step after the set's images are in place. A different file of that name is replaced only if `replace` (the plugin's
/// answer to the replace question, build_roms.py's --force); otherwise the step is returned to be asked about. Returns the step if
/// it still waits for that answer.
fn eeprom_step(dir: &Path, title: &str, e: Eeprom, replace: bool, out: &mut dyn FnMut(&str)) -> Option<Eeprom> {
    match e {
        Eeprom::None => {}
        Eeprom::NotFound(note) => out(&note),
        Eeprom::Refused(why) => {
            out(&format!("{title}: factory EEPROM NOT written: {why}"));
        }
        Eeprom::Ready(name, img, sha) => {
            let one = [(name, img, sha)];
            match rom::write_game(dir, &one, replace, Crash::None) {
                Ok(w) if w.is_empty() => out(&format!("  {}: the set's factory EEPROM, already in place and verified", one[0].0)),
                Ok(_) => out(&format!(
                    "  {} ({} bytes): the set's factory EEPROM, used only while the set has no save",
                    one[0].0,
                    one[0].1.len()
                )),
                Err(WriteError::Refused(_)) => {
                    let [(name, img, sha)] = one;
                    return Some(Eeprom::Ready(name, img, sha));
                }
                Err(WriteError::Failed { message, .. }) => {
                    out(&format!("{title}: factory EEPROM FAILED: {message}"));
                    out("  The file is either as it was or the complete verified image. Run the plugin again after fixing the problem.");
                }
                Err(WriteError::Crashed) => {}
            }
        }
    }
    None
}

fn report(title: &str, res: Result<Vec<String>, WriteError>, out: &mut dyn FnMut(&str)) -> bool {
    match res {
        Ok(w) => {
            out(&format!("{title}: written and verified: {}", w.join(", ")));
            true
        }
        Err(WriteError::Refused(c)) => {
            out(&format!("{title}: NOT written: {} already present and different", c.join(", ")));
            false
        }
        Err(WriteError::Failed { message, written }) => {
            out(&format!("{title}: FAILED: {message}"));
            if !written.is_empty() {
                out(&format!("  already replaced with verified images before the failure: {}", written.join(", ")));
            }
            out("  Every file is either as it was or a complete verified image. Run the plugin again after fixing the problem.");
            false
        }
        Err(WriteError::Crashed) => false,
    }
}

/// The plugin's start: scan, build, write what can be written without asking; ask before replacing any different file.
pub fn start(root: &Path, crash: Crash, out: &mut dyn FnMut(&str)) -> (Option<Pending>, Reply) {
    start_with(root, &rom::all_games(), crash, out)
}

/// start() with a given table (the whole table, gated sets included; the native tests also pass synthetic sets).
pub fn start_with(root: &Path, all: &[Game], crash: Crash, out: &mut dyn FnMut(&str)) -> (Option<Pending>, Reply) {
    start_validated(root, all, rom::VALIDATED_CLONES, crash, out)
}

/// start_with() with a given list of validated regional versions (the native tests also enable one, which the plugin never does).
pub fn start_validated(root: &Path, all: &[Game], validated: &[&str], crash: Crash, out: &mut dyn FnMut(&str)) -> (Option<Pending>, Reply) {
    out(&format!("Sega System 32 ROMs {VERSION}: builds the ROM images of the Sega System 32 core (mmnbass.System32) from your own MAME ROM sets."));
    let dir = root.join(COMMON);
    // every component below the card's root (Assets, segas32, common) must be a real folder, never a link: the plugin writes only
    // inside the card's own Assets/segas32/common
    let mut p = root.to_path_buf();
    let real = Path::new(COMMON).components().all(|c| {
        p.push(c);
        std::fs::symlink_metadata(&p).map(|m| m.file_type().is_dir()).unwrap_or(false)
    });
    if !real {
        out(&format!("There is no {COMMON} folder on the SD card. Install the Sega System 32 core first (merge its zip onto the card)."));
        out(&help());
        return (None, Reply::Exit);
    }
    for t in rom::remove_stale_tmps(&dir) {
        out(&format!("Removed {t}, left by an interrupted earlier run."));
    }
    let zips = match rom::zip_files(&dir) {
        Ok(z) => z,
        Err(e) => {
            out(&format!("Cannot list {COMMON}: {e}"));
            return (None, Reply::Exit);
        }
    };
    if zips.is_empty() {
        out(&format!("No .zip files in {COMMON}."));
        out(&help());
        return (None, Reply::Exit);
    }
    out(&format!("Reading {} zip file(s) in {COMMON}: {}", zips.len(), zips.join(", ")));
    // The whole table, gated sets included: their parts are recognised (so a gated set is named, not reported as incomplete) and
    // each set's own parts are those of build_roms.py.
    let wanted: HashSet<u32> =
        all.iter().flat_map(|g| g.parts.iter().map(|p| p.0).chain(g.eeprom.map(|e| e.0))).collect();
    let found = rom::scan(&dir, &zips, &wanted, &mut |w| out(&w));
    let (mut built_any, mut seen_any, mut pending) = (false, false, Vec::new());
    // as build_roms.py: incomplete sets are reported after the loop, once the sets complete (and validated) here are known
    let (mut incomplete, mut complete): (Vec<(&Game, rom::Built)>, Vec<&Game>) = (Vec::new(), Vec::new());
    for g in all {
        let own_found = rom::own_parts(g, all).iter().any(|c| found.contains_key(c));
        if !rom::included(g.id) {
            if own_found {
                seen_any = true;
                out(&format!("{}: not supported by this version of the plugin (MAME set {}); nothing written for it.", g.title, g.sets));
            }
            continue;
        }
        let mut b = rom::build(g, &found);
        let Some(images) = b.images.take() else {
            // as build_roms.py: a set none of whose own parts was supplied (at most parts it shares) is skipped quietly
            if own_found {
                seen_any = true;
                incomplete.push((g, b));
            }
            continue;
        };
        seen_any = true;
        if !rom::validated_in(g.id, validated) && rom::GATED_GAMES.contains(&g.id) {
            out(&format!(
                "{}: all {} parts found, but this game is not yet validated in this release: nothing written for it (MAME set {}); it is coming in a later release",
                g.title,
                g.parts.len(),
                g.sets
            ));
            continue;
        }
        if !rom::validated_in(g.id, validated) {
            out(&format!(
                "{}: all {} parts found, but this regional version is not yet validated in this release: nothing written for it (MAME set {})",
                g.title,
                g.parts.len(),
                g.sets
            ));
            continue;
        }
        if g.untested {
            out(&format!(
                "  note: {} is built from the MAME set definition; its main image has no hardware-tested SHA-256 yet (sha256 {})",
                g.id, images[0].2
            ));
        }
        complete.push(g);
        let eeprom = eeprom_plan(g, &found);
        let states: Result<Vec<State>, String> =
            images.iter().map(|(n, _, s)| rom::state(&dir, n, s).map_err(|e| format!("{n}: {e}"))).collect();
        let in_place = match states {
            Err(e) => {
                out(&format!("{}: NOT written: {e}", g.title));
                false
            }
            Ok(s) if s.iter().all(|x| *x == State::Identical) => {
                out(&format!("{}: already installed and verified ({}).", g.title, images.iter().map(|i| i.0.as_str()).collect::<Vec<_>>().join(", ")));
                built_any = true;
                true
            }
            Ok(s) if s.contains(&State::Different) => {
                // as build_roms.py without --force: nothing of the set (its EEPROM file included) is written unless replacing is allowed
                pending.push(PendingGame { title: g.title.to_string(), images: Some(images), eeprom });
                continue;
            }
            Ok(_) => {
                let r = rom::write_game(&dir, &images, false, crash);
                if matches!(r, Err(WriteError::Crashed)) {
                    return (None, Reply::Exit);
                }
                let ok = report(g.title, r, out);
                built_any |= ok;
                ok
            }
        };
        if in_place {
            reconstruction_note(g.id, out);
        }
        if in_place {
            if let Some(e) = eeprom_step(&dir, g.title, eeprom, false, out) {
                pending.push(PendingGame { title: g.title.to_string(), images: None, eeprom: e });
            }
        }
    }
    for (g, b) in &incomplete {
        let given: Vec<u32> = g.parts.iter().map(|p| p.0).filter(|c| found.contains_key(c)).collect();
        let cover: Vec<&str> =
            complete.iter().filter(|o| given.iter().any(|c| o.parts.iter().any(|p| p.0 == *c))).map(|o| o.title).collect();
        if b.wrong.is_empty() && given.iter().all(|c| complete.iter().any(|o| o.parts.iter().any(|p| p.0 == *c))) {
            // every part given for this set belongs to a set that is complete here (jparkjc's zip holds jparkj's program EPROM: the
            // same program): information, not a failure
            out(&format!(
                "  note: {} (MAME set {}) not built: the {} of its {} parts found are those of {}, built from the same files",
                g.title,
                g.sets,
                b.have,
                g.parts.len(),
                cover.join(", ")
            ));
            continue;
        }
        out(&format!("{}: NOT built ({} of {} parts found; MAME set {})", g.title, b.have, g.parts.len(), g.sets));
        if !b.missing.is_empty() {
            out(&format!(" missing parts:\n{}", b.missing.join("\n")));
        }
        if !b.wrong.is_empty() {
            out(&format!(" wrong parts:\n{}", b.wrong.join("\n")));
        }
    }
    if !pending.is_empty() {
        let mut clash = Vec::new();
        for p in &pending {
            let eeprom = match &p.eeprom {
                Eeprom::Ready(n, _, s) => Some((n, s)),
                _ => None,
            };
            for (n, s) in p.images.iter().flatten().map(|(n, _, s)| (n, s)).chain(eeprom) {
                if rom::state(&dir, n, s).ok() == Some(State::Different) {
                    clash.push(n.clone());
                }
            }
        }
        let query = format!(
            "These files in {COMMON} differ from the verified images: {}. Replace them with the verified images?",
            clash.join(", ")
        );
        return (
            Some(Pending { dir, games: pending }),
            Reply::Choice { name: ASK_REPLACE.into(), query, choices: vec![REPLACE.into(), KEEP.into()] },
        );
    }
    if !seen_any {
        out(&format!("No game built: none of the zip files contains a ROM part of a supported set ({}).", set_names()));
        out(&help());
    } else if built_any {
        out("Done. Start the Sega System 32 core on the Pocket and choose the game.");
    }
    (None, Reply::Exit)
}

/// The notice that a set's variant images (rom::variants) are reconstructions, after its images are in place.
fn reconstruction_note(id: &str, out: &mut dyn FnMut(&str)) {
    for v in rom::variants(id) {
        out(&format!(
            "  {id}_{}.bin: {}: a reconstruction from the {id} set, not a dump of an official release (English text, the original Japanese voices)",
            v.kind, v.title
        ));
    }
}

/// The answer to the replace question (or a Kill when `answer` is None).
pub fn answer(p: Pending, name: &str, answer: Option<&str>, out: &mut dyn FnMut(&str)) -> Reply {
    match (name, answer) {
        (ASK_REPLACE, Some(REPLACE)) => {
            let mut ok = true;
            for g in p.games {
                let in_place = match &g.images {
                    Some(imgs) => {
                        let r = report(&g.title, rom::write_game(&p.dir, imgs, true, Crash::None), out);
                        ok &= r;
                        r
                    }
                    None => true,
                };
                if in_place {
                    if let Some(id) = rom::games().iter().find(|x| x.title == g.title).map(|x| x.id) {
                        reconstruction_note(id, out);
                    }
                    eeprom_step(&p.dir, &g.title, g.eeprom, true, out);
                }
            }
            if ok {
                out("Done. Start the Sega System 32 core on the Pocket and choose the game.");
            }
        }
        (_, Some(_)) => {
            for g in &p.games {
                match (&g.images, &g.eeprom) {
                    (Some(_), _) => out(&format!("{}: kept the existing files; nothing written for this game.", g.title)),
                    (None, Eeprom::Ready(n, ..)) => {
                        out(&format!("  note: {n} already present in {COMMON}: kept (the plugin replaces it only if you say so)"))
                    }
                    (None, _) => {}
                }
            }
            if p.games.iter().any(|g| g.images.is_none()) {
                // only an EEPROM file was kept: that set's images are in place
                out("Done. Start the Sega System 32 core on the Pocket and choose the game.");
            }
        }
        (_, None) => out("Stopped. Nothing more was written."),
    }
    Reply::Exit
}
