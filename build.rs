use std::process::Command;

// Embeds the commit workbench was built from, so `workbench version` can tell
// which build is installed. Nix builds have no .git, so the flake passes the
// revision in through WORKBENCH_REV instead.
fn main() {
    println!("cargo:rerun-if-env-changed=WORKBENCH_REV");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/index");
    let rev = std::env::var("WORKBENCH_REV")
        .ok()
        .or_else(git_rev)
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=WORKBENCH_REV={rev}");
}

fn git_rev() -> Option<String> {
    let git = |args: &[&str]| Command::new("git").args(args).output().ok();
    let rev = git(&["rev-parse", "--short", "HEAD"]).filter(|o| o.status.success())?;
    let rev = String::from_utf8(rev.stdout).ok()?.trim().to_string();
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
        .is_some_and(|o| !o.stdout.is_empty());
    Some(if dirty { format!("{rev}-dirty") } else { rev })
}
