//! A small, strict zip reader (area A): the LinkedIn export, XLSX workbooks and DOCX files.
//!
//! Read in memory only (nothing is ever written to disk), within [`Limits`]: the entry count,
//! each entry's size, and the whole archive's expansion (the declared sizes, and again while
//! inflating, so an archive that lies about its sizes is stopped too). An entry whose name
//! leaves the archive (`..`, an absolute path, a drive letter) refuses the whole archive.
//! Stored and deflated entries only; encrypted entries and ZIP64 archives are not read.

use std::io::Read;

use crate::{ImportError, Limits};

/// One entry of the central directory.
#[derive(Debug, Clone)]
pub struct ZipEntry {
    /// The name, `/`-separated.
    pub name: String,
    method: u16,
    compressed: u64,
    size: u64,
    local: usize,
}

impl ZipEntry {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }

    /// The last part of the name (`Positions.csv`).
    pub fn base_name(&self) -> &str {
        self.name
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
    }
}

/// An opened archive: its entries, and the budget left for inflating them.
pub struct Zip<'a> {
    bytes: &'a [u8],
    pub entries: Vec<ZipEntry>,
    budget: u64,
    max_entry: u64,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(i)?,
        *b.get(i + 1)?,
        *b.get(i + 2)?,
        *b.get(i + 3)?,
    ]))
}

fn broken(what: &str) -> ImportError {
    ImportError::Unreadable(format!("the zip archive is damaged ({what})"))
}

/// Whether an entry name stays inside the archive.
fn safe_name(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') {
        return false;
    }
    let n = name.replace('\\', "/");
    if n.starts_with('/') {
        return false;
    }
    let b = n.as_bytes();
    if b.len() >= 2 && b[1] == b':' {
        return false;
    }
    !n.split('/').any(|part| part == "..")
}

impl<'a> Zip<'a> {
    /// Open an archive's bytes and check every entry against the limits.
    pub fn open(bytes: &'a [u8], limits: &Limits) -> Result<Zip<'a>, ImportError> {
        if bytes.len() as u64 > limits.max_file_bytes {
            return Err(ImportError::TooLarge("the file is over the size limit"));
        }
        if !bytes.starts_with(b"PK") {
            return Err(ImportError::Unreadable("it is not a zip archive".into()));
        }
        // End of central directory: the last `PK\x05\x06` within the final 64 KiB + 22 bytes.
        let start = bytes.len().saturating_sub(65_557);
        let eocd = (start..bytes.len().saturating_sub(21))
            .rev()
            .find(|&i| bytes.get(i..i + 4) == Some(b"PK\x05\x06"))
            .ok_or_else(|| broken("no directory"))?;
        let count = u16_at(bytes, eocd + 10).ok_or_else(|| broken("truncated"))?;
        let dir_at = u32_at(bytes, eocd + 16).ok_or_else(|| broken("truncated"))?;
        if count == 0xFFFF || dir_at == 0xFFFF_FFFF {
            return Err(ImportError::Unsupported("a ZIP64 archive".into()));
        }
        if u32::from(count) > limits.max_zip_entries {
            return Err(ImportError::TooLarge("too many entries in the zip"));
        }
        let mut entries = Vec::with_capacity(usize::from(count));
        let mut declared: u64 = 0;
        let mut p = dir_at as usize;
        for _ in 0..count {
            if bytes.get(p..p + 4) != Some(b"PK\x01\x02") {
                return Err(broken("bad directory entry"));
            }
            let t = || broken("truncated");
            let flags = u16_at(bytes, p + 8).ok_or_else(t)?;
            let method = u16_at(bytes, p + 10).ok_or_else(t)?;
            let compressed = u64::from(u32_at(bytes, p + 20).ok_or_else(t)?);
            let size = u64::from(u32_at(bytes, p + 24).ok_or_else(t)?);
            let name_len = usize::from(u16_at(bytes, p + 28).ok_or_else(t)?);
            let extra_len = usize::from(u16_at(bytes, p + 30).ok_or_else(t)?);
            let comment_len = usize::from(u16_at(bytes, p + 32).ok_or_else(t)?);
            let local = u32_at(bytes, p + 42).ok_or_else(t)? as usize;
            let raw = bytes.get(p + 46..p + 46 + name_len).ok_or_else(t)?;
            let name = String::from_utf8_lossy(raw).replace('\\', "/");
            if !safe_name(&name) {
                return Err(ImportError::Refused(
                    "the zip has an entry whose path leaves the archive".into(),
                ));
            }
            if flags & 1 == 1 {
                return Err(ImportError::Unsupported("an encrypted zip".into()));
            }
            if size > limits.max_file_bytes {
                return Err(ImportError::TooLarge("an entry in the zip is too large"));
            }
            declared = declared.saturating_add(size);
            if declared > limits.max_zip_expanded_bytes {
                return Err(ImportError::TooLarge("the zip expands too far"));
            }
            entries.push(ZipEntry {
                name,
                method,
                compressed,
                size,
                local,
            });
            p += 46 + name_len + extra_len + comment_len;
        }
        Ok(Zip {
            bytes,
            entries,
            budget: limits.max_zip_expanded_bytes,
            max_entry: limits.max_file_bytes,
        })
    }

    /// The entry called `name` (exact, `/`-separated), if any.
    pub fn find(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// One entry's bytes. Counts against the archive's expansion budget.
    pub fn read(&mut self, entry: &ZipEntry) -> Result<Vec<u8>, ImportError> {
        let b = self.bytes;
        let local = entry.local;
        if b.get(local..local + 4) != Some(b"PK\x03\x04") {
            return Err(broken("bad entry header"));
        }
        let lname = usize::from(u16_at(b, local + 26).ok_or_else(|| broken("truncated"))?);
        let lextra = usize::from(u16_at(b, local + 28).ok_or_else(|| broken("truncated"))?);
        let data_at = local + 30 + lname + lextra;
        let end = usize::try_from(entry.compressed)
            .ok()
            .and_then(|c| data_at.checked_add(c))
            .ok_or_else(|| broken("bad entry size"))?;
        let data = b
            .get(data_at..end)
            .ok_or_else(|| broken("truncated entry"))?;
        let cap = entry.size.min(self.budget).min(self.max_entry);
        let mut out = Vec::new();
        match entry.method {
            0 => out.extend_from_slice(data),
            8 => {
                flate2::read::DeflateDecoder::new(data)
                    .take(cap + 1)
                    .read_to_end(&mut out)
                    .map_err(|_| broken("an entry cannot be inflated"))?;
            }
            _ => {
                return Err(ImportError::Unsupported(
                    "a zip entry compressed in a way we do not read".into(),
                ));
            }
        }
        let got = out.len() as u64;
        if got > entry.size {
            return Err(ImportError::Refused(
                "a zip entry is larger than the archive says".into(),
            ));
        }
        if got > self.budget {
            return Err(ImportError::TooLarge("the zip expands too far"));
        }
        self.budget -= got;
        Ok(out)
    }

    /// The entry called `name`'s bytes, or `None` when there is no such entry.
    pub fn read_named(&mut self, name: &str) -> Result<Option<Vec<u8>>, ImportError> {
        match self.find(name).cloned() {
            Some(e) => self.read(&e).map(Some),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_leave_the_archive() {
        for bad in [
            "../x",
            "a/../../x",
            "/etc/passwd",
            "C:/x",
            "c:\\x",
            "\\\\host\\x",
            "",
        ] {
            assert!(!safe_name(bad), "{bad}");
        }
        for ok in [
            "Positions.csv",
            "xl/worksheets/sheet1.xml",
            "a/b/",
            "..x/y",
            "x..y",
        ] {
            assert!(safe_name(ok), "{ok}");
        }
    }

    #[test]
    fn not_a_zip() {
        assert!(matches!(
            Zip::open(b"hello", &Limits::default()),
            Err(ImportError::Unreadable(_))
        ));
        assert!(matches!(
            Zip::open(b"PK\x03\x04 junk", &Limits::default()),
            Err(ImportError::Unreadable(_))
        ));
    }
}
