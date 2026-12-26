//! レジストリ（HKCU だけ。管理者の権限は要らない）の読み書き。常駐・右クリックのメニュー・Windows のキーの登録が使う。

use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ,
    RRF_RT_REG_SZ,
};

fn said(what: &str, r: WIN32_ERROR) -> String {
    format!("レジストリを{what}: {}", r.to_hresult().message())
}

/// キーを作って文字列の値を書く（名前が空なら既定の値）。
pub fn put(path: &str, values: &[(&str, &str)]) -> Result<(), String> {
    let mut key = HKEY::default();
    let made = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(path), &mut key) };
    if made.is_err() {
        return Err(said("書けません", made));
    }
    let r = values.iter().try_for_each(|(name, value)| {
        let bytes: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let r = unsafe { RegSetValueExW(key, &HSTRING::from(*name), None, REG_SZ, Some(&bytes)) };
        r.is_ok().then_some(()).ok_or_else(|| said("書けません", r))
    });
    unsafe {
        let _ = RegCloseKey(key);
    }
    r
}

/// 文字列の値を読む（無ければ None）。
pub fn read(path: &str, name: &str) -> Option<String> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let get = |buf: Option<*mut core::ffi::c_void>, size: &mut u32| unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &path, &name, RRF_RT_REG_SZ, None, buf, Some(size))
    };
    let mut size = 0u32;
    if get(None, &mut size).is_err() {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    get(Some(buf.as_mut_ptr().cast()), &mut size).is_ok().then(|| crate::winctl::from_wide(&buf))
}

fn gone(r: WIN32_ERROR) -> Result<(), String> {
    if r.is_err() && r != ERROR_FILE_NOT_FOUND {
        return Err(said("消せません", r));
    }
    Ok(())
}

/// 値を消す（無くてもよい）。
pub fn remove(path: &str, name: &str) -> Result<(), String> {
    gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name)) })
}

/// キーを、中身ごと消す（無くてもよい）。
pub fn remove_tree(path: &str) -> Result<(), String> {
    gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path)) })
}
