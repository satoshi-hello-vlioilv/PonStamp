//! Windows だけのコード（`#[cfg(windows)]`）を、Linux から Windows 向けに型と lint を確かめる（CLAUDE.md）。
//!
//! ```text
//! cargo tools wincheck
//! ```
//! 窓（ui/）は GPUI なので、Linux から Windows 向けにそのまま組める（Tauri のときは作る前の準備が Windows の道具を要り、できなかった）。
//! `cargo clippy -p ponstamp-ui --target x86_64-pc-windows-msvc --all-targets -- -D warnings` を流す。先に `rustup target add x86_64-pc-windows-msvc` が要る。

use std::path::Path;
use std::process::Command;

/// Windows 向けの clippy の引数。
pub const ARGS: [&str; 9] = ["clippy", "-p", "ponstamp-ui", "--target", "x86_64-pc-windows-msvc", "--all-targets", "--", "-D", "warnings"];

/// 流す。→ clippy の終了コード
pub fn run(repo: &Path) -> Result<i32, String> {
    println!("cargo {}", ARGS.join(" "));
    let status = Command::new("cargo").args(ARGS).current_dir(repo).status().map_err(|e| format!("cargo を動かせません: {e}"))?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 確かめる対象は、窓の crate（名前は ui/Cargo.toml と同じ）
    #[test]
    fn checks_the_window_crate_for_windows() {
        let cargo = crate::repo::read_text(&crate::repo::root().join("ui/Cargo.toml")).unwrap().0;
        assert!(cargo.contains(&format!("name = \"{}\"", ARGS[2])));
        assert!(cargo.contains("[target.'cfg(windows)'.dependencies]"), "Windows 向けの部品がある");
        assert!(ARGS.contains(&"x86_64-pc-windows-msvc") && ARGS.contains(&"warnings"));
    }
}
