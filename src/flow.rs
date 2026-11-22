// SPDX-License-Identifier: GPL-3.0-or-later
//! What the plugin does and says, independent of the plugin API (so native tests can drive it with a fake SD card).
//! The SD card is the folder `root` (the hosts mount it as "pocket"); everything read or written is in
//! `root/Assets/segas32/common`, and only the core's own image names (and their ".tmp" files) are ever written there.

use crate::rom::{self, Crash, State, WriteError};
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

pub struct Pending {
    pub dir: PathBuf,
    pub games: Vec<(String, Vec<(String, Vec<u8>, &'static str)>)>,
}

fn help() -> String {
    format!(
        "How to use: copy your MAME ROM set zips into {COMMON} on the SD card (ga2u.zip for Golden Axe: The Revenge of Death \
         Adder, spidman.zip for Spider-Man: The Video Game; a split ga2u set also needs its parent ga2.zip; merged and non-merged \
         sets work too), then run this plugin again. ROMs are not included with the core or this plugin."
    )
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
    out(&format!("Sega System 32 ROMs {VERSION}: builds the ROM images of the Sega System 32 core (mmnbass.System32) from your own MAME ROM sets."));
    let dir = root.join(COMMON);
    if !std::fs::symlink_metadata(&dir).map(|m| m.is_dir()).unwrap_or(false) {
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
    let games = rom::games();
    let wanted: HashSet<u32> = games.iter().flat_map(|g| g.parts.iter().map(|p| p.0)).collect();
    let found = rom::scan(&dir, &zips, &wanted, &mut |w| out(&w));
    let (mut built_any, mut seen_any, mut pending) = (false, false, Vec::new());
    for g in &games {
        let b = rom::build(g, &found);
        if b.have > 0 {
            seen_any = true;
        }
        let Some(images) = b.images else {
            if b.have > 0 {
                out(&format!("{}: NOT built ({} of {} parts found; MAME set {})", g.title, b.have, g.parts.len(), g.sets));
                if !b.missing.is_empty() {
                    out(&format!(" missing parts:\n{}", b.missing.join("\n")));
                }
                if !b.wrong.is_empty() {
                    out(&format!(" wrong parts:\n{}", b.wrong.join("\n")));
                }
            }
            continue;
        };
        let states: Result<Vec<State>, String> =
            images.iter().map(|(n, _, s)| rom::state(&dir, n, s).map_err(|e| format!("{n}: {e}"))).collect();
        match states {
            Err(e) => out(&format!("{}: NOT written: {e}", g.title)),
            Ok(s) if s.iter().all(|x| *x == State::Identical) => {
                out(&format!("{}: already installed and verified ({}).", g.title, images.iter().map(|i| i.0.as_str()).collect::<Vec<_>>().join(", ")));
                built_any = true;
            }
            Ok(s) if s.contains(&State::Different) => pending.push((g.title.to_string(), images)),
            Ok(_) => {
                let r = rom::write_game(&dir, &images, false, crash);
                if matches!(r, Err(WriteError::Crashed)) {
                    return (None, Reply::Exit);
                }
                built_any |= report(g.title, r, out);
            }
        }
    }
    if !pending.is_empty() {
        let mut clash = Vec::new();
        for (_, imgs) in &pending {
            for (n, _, s) in imgs {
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
        out("No game built: none of the zip files contains a ga2u or spidman ROM part.");
        out(&help());
    } else if built_any {
        out("Done. Start the Sega System 32 core on the Pocket and choose the game.");
    }
    (None, Reply::Exit)
}

/// The answer to the replace question (or a Kill when `answer` is None).
pub fn answer(p: Pending, name: &str, answer: Option<&str>, out: &mut dyn FnMut(&str)) -> Reply {
    match (name, answer) {
        (ASK_REPLACE, Some(REPLACE)) => {
            let mut ok = true;
            for (title, imgs) in &p.games {
                ok &= report(title, rom::write_game(&p.dir, imgs, true, Crash::None), out);
            }
            if ok {
                out("Done. Start the Sega System 32 core on the Pocket and choose the game.");
            }
        }
        (_, Some(_)) => {
            for (title, _) in &p.games {
                out(&format!("{title}: kept the existing files; nothing written for this game."));
            }
        }
        (_, None) => out("Stopped. Nothing more was written."),
    }
    Reply::Exit
}
