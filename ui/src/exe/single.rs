//! 1 つだけ起動する。2 つ目に開かれた窓は、先に開いている窓に頼み事（前に出す・右クリックのメニューからのコピー）を伝えて、すぐに閉じる。
//!
//! 作業場所（この PC の %LOCALAPPDATA%\PonStamp。試しは PONSTAMP_LOCAL_ROOT）の run\instance.lock を、開いている間だけ排他で握る。
//! 握れなければ 2 つ目。頼みは run\wake に書き（1 行目は頼んだ時刻・2 行目は頼み事）、1 つ目は窓の見回りでその中身の変化に気づいて窓を前に出す。
//! ポートも名前付きの管も使わない（プロキシ・権限・古いサーバーの残りに左右されない）。握りは窓が終われば OS が外す（落ちても残らない）。

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// この窓が握っている印（終わる前に手放す。終わり際の後始末が長引いても、次に開く窓を止めない）。
static HELD: Mutex<Option<Instance>> = Mutex::new(None);

/// 1 つ目の窓が握っている印と、頼みの見張り。
pub struct Instance {
    _lock: File,
    wake: PathBuf,
    /// 前に読んだ頼みの中身（更新時刻は粗い〈Windows は十数ミリ秒〉ので、続けて 2 回頼まれても気づけるよう、中身で比べる）
    seen: Option<String>,
}

fn run_dir(root: &Path) -> PathBuf {
    root.join("run")
}

fn read_wake(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

/// 握る。→ Some: 1 つ目（握った）・None: ほかの窓が開いている
pub fn acquire(root: &Path) -> Result<Option<Instance>, String> {
    let dir = run_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")).map_err(|e| e.to_string())?;
    match f.try_lock() {
        Ok(()) => {
            let wake = dir.join("wake");
            let seen = read_wake(&wake);
            Ok(Some(Instance { _lock: f, wake, seen }))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.to_string()),
    }
}

/// ほかの窓がもう握っているか（頼めば届くか）。
pub fn busy(root: &Path) -> bool {
    matches!(acquire(root), Ok(None))
}

/// 握る。ほかの窓が握っていれば、`patience` の間は待って取り直す（前の窓から渡されて開いたとき。前の窓が終わりきる前でも取りこぼさない）。
pub fn acquire_within(root: &Path, patience: Duration) -> Result<Option<Instance>, String> {
    let end = Instant::now() + patience;
    loop {
        let got = acquire(root)?;
        if got.is_some() || Instant::now() >= end {
            return Ok(got);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 握った印をこの窓の終わりまで持つ。
pub fn hold(i: Instance) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(i);
}

/// 前の見回りの後に、2 つ目の窓から頼まれたか（頼み事。空なら「前に出す」だけ）。
pub fn woken() -> Option<String> {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(Instance::woken)
}

/// 印を手放す（終わる直前に呼ぶ。2 度目は何もしない）。
pub fn release() {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// 2 つ目の窓が、1 つ目に頼む（request は頼み事。空なら「前に出て」）。
pub fn wake(root: &Path, request: &str) {
    let dir = run_dir(root);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("wake"), format!("{}\n{request}", chrono::Local::now().to_rfc3339()));
}

impl Instance {
    /// 前の見回りの後に頼まれたか（頼み事を返す）。
    pub fn woken(&mut self) -> Option<String> {
        let now = read_wake(&self.wake)?;
        if self.seen.as_deref() == Some(now.as_str()) {
            return None;
        }
        let request = now.lines().nth(1).unwrap_or("").to_string();
        self.seen = Some(now);
        Some(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_asks_the_first() {
        let root = std::env::temp_dir().join(format!("ps-single-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut first = acquire(&root).unwrap().expect("1 つ目は握れる");
        assert!(acquire(&root).unwrap().is_none(), "握っている間は 2 つ目");
        assert!(first.woken().is_none());
        wake(&root, "copy:2");
        assert_eq!(first.woken().as_deref(), Some("copy:2"), "頼みと頼み事に気づく");
        assert!(first.woken().is_none(), "同じ頼みは 1 回だけ");
        wake(&root, "");
        assert_eq!(first.woken().as_deref(), Some(""), "前に出すだけの頼み");
        hold(first);
        assert!(acquire(&root).unwrap().is_none(), "持っている間は握れない");
        release();
        // 同じ試験の中で別の試験が子プロセスを作ると、作る瞬間だけ握りの印が子へ受け継がれる（exec で閉じる）。少し待てば外れる
        let t0 = std::time::Instant::now();
        let next = acquire_within(&root, Duration::from_secs(5)).unwrap();
        assert!(next.is_some(), "手放したら次の窓が握れる");
        assert!(t0.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&root);
    }
}
