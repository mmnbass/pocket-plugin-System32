// SPDX-License-Identifier: GPL-3.0-or-later
//! Run plugin.wasm once against a real SD card, set up like pupdate / Pocket Sync (card = "pocket", private "host" folder, WASI, no
//! network hosts, 5-minute limit). Prints the plugin's log and messages. Any question is answered "Keep the existing files", so
//! this runner can never replace an existing file.
//!     cargo run -p e2e --release --bin run_card -- <plugin.wasm> <card root> <host folder>
use extism::{host_fn, Manifest, PluginBuilder, UserData, Wasm, PTR};
use std::time::{Duration, Instant};

host_fn!(print_msg(log: String; msg: String) {
    let l = log.get()?;
    print!("{msg}");
    l.lock().unwrap().push_str(&msg);
    Ok(())
});
host_fn!(open_url(_u: (); url: String) {
    println!("[open_url requested: {url}]");
    Ok(())
});

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let manifest = Manifest::new([Wasm::file(&a[1])])
        .with_allowed_path(a[2].clone(), "pocket")
        .with_allowed_path(a[3].clone(), "host")
        .with_timeout(Duration::from_secs(300));
    let log = UserData::new(String::new());
    let mut p = PluginBuilder::new(manifest)
        .with_wasi(true)
        .with_function("print_msg", [PTR], [PTR], log.clone(), print_msg)
        .with_function("open_url", [PTR], [PTR], UserData::new(()), open_url)
        .build()
        .expect("plugin loads");
    let t = Instant::now();
    let mut out: serde_json::Value = serde_json::from_str(p.call::<&str, &str>("start", "").unwrap()).unwrap();
    println!("[plugin message: {out}]");
    while let Some(name) = out.get("Choice").and_then(|c| c["name"].as_str()).map(String::from) {
        let answer = serde_json::json!({"Answer": {"name": name, "value": "Keep the existing files"}});
        println!("[answering: {answer}]");
        out = serde_json::from_str(p.call::<&str, &str>("handle_response", &answer.to_string()).unwrap()).unwrap();
        println!("[plugin message: {out}]");
    }
    println!("[elapsed {:.1} s]", t.elapsed().as_secs_f64());
}
