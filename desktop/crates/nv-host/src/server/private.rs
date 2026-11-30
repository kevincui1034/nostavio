//! Security round (H9j): the data folder (with `host.json`, which holds the local token) for
//! the current user only, where the platform lets the host say so.
//!
//! - Windows: the default folder (`%LOCALAPPDATA%\Nostavio`) inherits the profile's access list:
//!   the user, `SYSTEM` and `Administrators` (and whatever else an administrator added to the
//!   profile folder). A custom `--data-dir` outside the user's profile inherits its parent's
//!   instead, and a folder made at a drive's root gives every signed-in user `Modify` on it. So
//!   only a data folder outside the profile gets a protected access list of its own: the user,
//!   `SYSTEM` and `Administrators`, full control, inherited by everything in it
//!   ([`needs_own_acl`], [`restrict`]).
//! - Unix (the macOS port): the folder is made `0700` whatever the umask gave it, and
//!   `host.json` is written `0600` (`nv_proto::LocalEndpoint::write`).

use std::path::Path;

/// Windows: whether `dir` is outside the user's profile folder `home` (compared without case,
/// after `\\?\` and trailing separators are dropped), so it does not inherit the profile's
/// user-only access list.
pub fn needs_own_acl(dir: &Path, home: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('/', "\\");
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
        s.trim_end_matches('\\').to_lowercase()
    };
    let (d, h) = (norm(dir), norm(home));
    !(h.len() > 3 && (d == h || d.starts_with(&format!("{h}\\"))))
}

/// Make the data folder the current user's alone where needed (see the module docs). Errors
/// are logged and the host goes on (a folder it may not change is the user's own choice).
pub fn restrict_data_dir(dir: &Path) {
    if let Err(e) = std::fs::create_dir_all(dir) {
        tracing::warn!("cannot make the data folder: {}", e.kind());
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)) {
            tracing::warn!("cannot make the data folder private: {}", e.kind());
        }
    }
    #[cfg(windows)]
    {
        let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) else {
            return;
        };
        if !needs_own_acl(dir, &home) {
            return;
        }
        match restrict(dir) {
            Ok(()) => tracing::info!("the data folder outside the profile is now this user's only"),
            Err(e) => tracing::warn!("cannot make the data folder private: {}", e.kind()),
        }
    }
}

/// Windows: a protected access list on `dir`: this user, `SYSTEM` and `Administrators`, full
/// control, inherited by every file and folder in it; nothing inherited from above.
#[cfg(windows)]
#[allow(unsafe_code)] // the token's user, an SDDL string to an ACL, and SetNamedSecurityInfoW.
pub fn restrict(dir: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let fail = || std::io::Error::last_os_error();
    // The current user's SID as text.
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo-handle of this process and an out-parameter.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(fail());
    }
    let mut len: u32 = 0;
    // SAFETY: the documented size query.
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len) };
    let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
    // SAFETY: `buf` holds at least `len` bytes, aligned for TOKEN_USER.
    let ok =
        unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) };
    // SAFETY: the token opened above, closed once.
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(fail());
    }
    // SAFETY: GetTokenInformation filled `buf` with a TOKEN_USER.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: a valid SID inside `buf`; the string is freed with LocalFree below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(fail());
    }
    // SAFETY: a nul-terminated string ConvertSidToStringSidW allocated.
    let sid_text = unsafe {
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        s
    };
    drop(buf);
    if !sid_text.starts_with("S-1-") || sid_text.contains(['(', ')', ';']) {
        return Err(std::io::Error::other("not a SID"));
    }
    let sddl = format!("D:PAI(A;OICI;FA;;;{sid_text})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    let sddl: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: a nul-terminated SDDL string; the descriptor is freed with LocalFree below.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(fail());
    }
    let mut present = 0;
    let mut defaulted = 0;
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: the descriptor made above and three out-parameters.
    let got = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) };
    let path: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let rc = if got != 0 && present != 0 {
        // SAFETY: a nul-terminated path and the DACL inside `sd`, alive until LocalFree.
        unsafe {
            SetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null(),
            )
        }
    } else {
        1
    };
    // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
    unsafe { LocalFree(sd) };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_outside_the_profile_gets_its_own_list() {
        let home = Path::new(r"C:\Users\Juno");
        assert!(!needs_own_acl(
            Path::new(r"C:\Users\Juno\AppData\Local\Nostavio"),
            home
        ));
        assert!(!needs_own_acl(Path::new(r"c:/users/juno/nv-data"), home));
        assert!(!needs_own_acl(Path::new(r"\\?\C:\Users\Juno\x"), home));
        assert!(!needs_own_acl(Path::new(r"C:\Users\Juno"), home));
        assert!(needs_own_acl(Path::new(r"C:\nv-data"), home));
        assert!(needs_own_acl(Path::new(r"D:\Nostavio"), home));
        assert!(
            needs_own_acl(Path::new(r"C:\Users\Juno2\x"), home),
            "a look-alike"
        );
        assert!(needs_own_acl(Path::new(r"C:\Users\Public\Nostavio"), home));
        assert!(
            needs_own_acl(Path::new(r"C:\x"), Path::new(r"C:\")),
            "never a whole drive"
        );
    }

    /// Windows: the folder's list afterwards names only this user, SYSTEM and Administrators,
    /// and inherits nothing (read back with `icacls`).
    #[cfg(windows)]
    #[test]
    fn the_list_names_only_the_user_system_and_administrators() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("data");
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        std::fs::write(dir.join("host.json"), b"{}").unwrap();
        restrict(&dir).unwrap();
        for p in [dir.clone(), dir.join("host.json"), dir.join("logs")] {
            let out = std::process::Command::new("icacls")
                .arg(&p)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let entries: Vec<&str> = text.lines().take_while(|l| !l.trim().is_empty()).collect();
            assert_eq!(entries.len(), 3, "{text}");
            assert!(text.contains("NT AUTHORITY\\SYSTEM"), "{text}");
            assert!(text.contains("BUILTIN\\Administrators"), "{text}");
            for wider in [
                "Everyone",
                "BUILTIN\\Users",
                "Authenticated Users",
                "CodexSandbox",
            ] {
                assert!(!text.contains(wider), "{wider} in {text}");
            }
            if p == dir {
                assert!(
                    !text.contains("(I)"),
                    "nothing inherited on the folder: {text}"
                );
            }
        }
    }
}
