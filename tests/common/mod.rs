use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const TOTAL: &str = "\
fn total(items: &[Item]) -> u32 {
    let mut sum = 0;
    for item in items {
        if item.active {
            sum += item.price * item.quantity;
        }
    }
    if sum > 100 {
        log(\"discount applied\");
        sum -= 10;
    }
    sum
}
";

pub fn renamed() -> String {
    TOTAL.replace("total", "weight").replace("item", "parcel")
}

pub fn repo(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "--quiet"]);
    dir
}

pub fn git(dir: &Path, args: &[&str]) {
    // The user's global config may sign commits, which is slow or prompts.
    let status = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success());
}

pub fn commit_all(dir: &Path) {
    git(dir, &["add", "."]);
    git(dir, &["commit", "--quiet", "-m", "change"]);
}
