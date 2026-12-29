use std::process::Command;

fn main() {
    for path in ["docs.ts", "../shared", "../supabase/functions/stash"] {
        println!("cargo:rerun-if-changed={path}");
    }
    let status = Command::new("node")
        .arg("docs.ts")
        .status()
        .expect("Node 24");
    assert!(status.success(), "Could not build the Stash API documents");
}
