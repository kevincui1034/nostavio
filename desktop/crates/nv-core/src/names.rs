//! Computer names, pure (the macOS port). The host shows its own name in the window's chip and
//! the window gives its name when pairing with another PC; on a Mac both read
//! `scutil --get ComputerName` (`Robin’s MacBook Air`) and clean it here. The commands are run
//! by `nv-host` (`lib.rs`) and `nv-shell` (`hosts.rs`); `nv_host::clean_computer_name`
//! re-exports this function.

/// The longest computer name shown.
pub const MAX_HOST_NAME: usize = 63;

/// A computer name as printed by `scutil --get ComputerName`, made safe to show: the first
/// line, control characters dropped, trimmed, at most [`MAX_HOST_NAME`] characters. `None`
/// when nothing is left.
pub fn clean_computer_name(raw: &str) -> Option<String> {
    let line = raw.lines().next()?;
    let clean: String = line.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    let cut: String = clean.chars().take(MAX_HOST_NAME).collect();
    let cut = cut.trim_end().to_string();
    (!cut.is_empty()).then_some(cut)
}
