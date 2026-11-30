// SPDX-License-Identifier: GPL-3.0-or-later
//! pocket-plugin (https://github.com/openfpga-library/pocket-plugin) for pupdate and Pocket Sync: builds the ROM images of the
//! Sega System 32 core (mmnbass.System32) from the user's own MAME ROM sets in Assets/segas32/common on the SD card, and for the
//! Alien3 sets their factory EEPROM file `<set>_eeprom.bin` (see flow.rs: same semantics as build_roms.py; a different existing file
//! is replaced only after the replace question, the plugin's equivalent of build_roms.py's --force).
//! No ROM data is contained in this plugin, and it makes no network requests (plugin.json allows no hosts). It reads and writes only
//! in Assets/segas32/common, never in Saves/.

pub mod flow;
pub mod rom;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use crate::flow::{self, Pending, Reply};
    use crate::rom::Crash;
    use extism_pdk::*;
    use serde::{Deserialize, Serialize};
    use std::path::Path;
    use std::sync::Mutex;

    // The message types of pocket-plugin's reference plugin (serde's externally tagged JSON).
    #[derive(Clone, Serialize, ToBytes)]
    #[encoding(Json)]
    pub enum PluginMessage {
        Choice { name: String, query: String, choices: Vec<String> },
        Exit,
    }

    #[derive(Deserialize)]
    struct Answer {
        name: String,
        value: String,
    }

    /// The host's message: {"Answer": {"name": .., "value": ..}}, or Kill. pupdate, Pocket Sync and pocket-plugin's demo host send
    /// Kill as "Kill"; pocket-plugin's README shows {"Kill": {}}. Both are accepted, and anything unrecognised is treated as Kill.
    fn parse(input: &str) -> Option<Answer> {
        let v: serde_json::Value = serde_json::from_str(input).ok()?;
        serde_json::from_value(v.get("Answer")?.clone()).ok()
    }

    #[host_fn]
    unsafe extern "ExtismHost" {
        fn print_msg(message: &str) -> ();
    }

    fn println(msg: &str) {
        unsafe {
            let _ = print_msg(&format!("{msg}\n"));
        }
    }

    static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

    fn to_message(r: Reply) -> PluginMessage {
        match r {
            Reply::Choice { name, query, choices } => PluginMessage::Choice { name, query, choices },
            Reply::Exit => PluginMessage::Exit,
        }
    }

    #[plugin_fn]
    pub fn start() -> FnResult<PluginMessage> {
        let (pending, reply) = flow::start(Path::new("pocket"), Crash::None, &mut |m| println(m));
        *PENDING.lock().unwrap() = pending;
        Ok(to_message(reply))
    }

    #[plugin_fn]
    pub fn handle_response(input: String) -> FnResult<PluginMessage> {
        let Some(p) = PENDING.lock().unwrap().take() else { return Ok(PluginMessage::Exit) };
        let reply = match parse(&input) {
            Some(Answer { name, value }) => flow::answer(p, &name, Some(&value), &mut |m| println(m)),
            None => flow::answer(p, "", None, &mut |m| println(m)),
        };
        Ok(to_message(reply))
    }
}
