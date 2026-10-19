//! Which symbol file goes with a kernel, and where to get it.
//!
//! A kernel's debug directory names the symbol file made with it by a GUID and
//! an age, and the file's name. A symbol server keeps the file at a path made
//! of all three, so the right file for a kernel is the one at that path and no
//! other — a file of the same name from another build has other offsets.

use std::{
    fmt::Write as _,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use object::{Object, read::pe::PeFile64};

/// The symbol server every Windows symbol file is published on.
pub const MICROSOFT: &str = "https://msdl.microsoft.com/download/symbols";

/// The identity a symbol server expects of a client.
const USER_AGENT: &str = "Microsoft-Symbol-Server/10.0.0.0";

/// Which symbol file a binary was built with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The file's name, without the directory it was built in.
    pub name: String,
    /// The signature that makes the file one build's: the GUID and the age,
    /// as a symbol server spells them.
    pub signature: String,
}

impl Identity {
    /// Reads the identity out of the debug directory of the 64-bit kernel in
    /// `image`.
    ///
    /// # Errors
    ///
    /// If the bytes are not a 64-bit image, or it names no symbol file.
    pub fn of(image: &[u8]) -> Result<Self> {
        let file = PeFile64::parse(image).context("the kernel is not a 64-bit PE image")?;
        let code_view = file
            .pdb_info()
            .context("the kernel's debug directory could not be read")?
            .context("the kernel names no symbol file")?;
        let path = String::from_utf8_lossy(code_view.path());
        Ok(Self {
            name: path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned(),
            signature: signature(code_view.guid(), code_view.age()),
        })
    }

    /// Where a symbol server at `server` keeps the file.
    #[must_use]
    pub fn url(&self, server: &str) -> String {
        format!(
            "{}/{}/{}/{}",
            server.trim_end_matches('/'),
            self.name,
            self.signature,
            self.name
        )
    }
}

/// A GUID as the bytes a debug directory holds, and an age, spelled as a symbol
/// server does: the GUID's fields as upper-case hexadecimal, the first three in
/// the order a person reads them, then the age without padding.
fn signature(guid: [u8; 16], age: u32) -> String {
    let first = u32::from_le_bytes([guid[0], guid[1], guid[2], guid[3]]);
    let second = u16::from_le_bytes([guid[4], guid[5]]);
    let third = u16::from_le_bytes([guid[6], guid[7]]);
    let tail = guid[8..].iter().fold(String::new(), |mut text, byte| {
        // Writing to a string cannot fail.
        let _ = write!(text, "{byte:02X}");
        text
    });
    format!("{first:08X}{second:04X}{third:04X}{tail}{age:X}")
}

/// The symbol file for `identity`, on disk: in `cache` if it is there, and
/// downloaded from `server` into it if it is not.
///
/// # Errors
///
/// If the server does not have the file, cannot be reached, or the cache cannot
/// be written.
pub fn fetch(identity: &Identity, server: &str, cache: &Path) -> Result<PathBuf> {
    let directory = cache.join(&identity.name).join(&identity.signature);
    let file = directory.join(&identity.name);
    if file.is_file() {
        return Ok(file);
    }
    fs::create_dir_all(&directory)
        .with_context(|| format!("{} could not be created", directory.display()))?;
    let url = identity.url(server);
    eprintln!("ntos: downloading {url}");
    let mut response = ureq::get(&url)
        .header("User-Agent", USER_AGENT)
        .call()
        .with_context(|| format!("{url} could not be downloaded"))?;
    // Into a file that is not the one looked for, so that a download that stops
    // part-way is not mistaken for the symbols on the next run.
    let partial = directory.join(format!("{}.partial", identity.name));
    let mut into = File::create(&partial)
        .with_context(|| format!("{} could not be created", partial.display()))?;
    let copied = io::copy(&mut response.body_mut().as_reader(), &mut into)
        .with_context(|| format!("{url} stopped being downloaded"))?;
    if copied == 0 {
        bail!("{url} was empty");
    }
    drop(into);
    fs::rename(&partial, &file)
        .with_context(|| format!("{} could not be put in place", file.display()))?;
    Ok(file)
}

/// Where downloaded symbol files are kept: the user's cache, in a directory of
/// this tool's.
///
/// # Errors
///
/// If the machine has no per-user cache directory.
pub fn default_cache() -> Result<PathBuf> {
    dirs::cache_dir()
        .map(|cache| cache.join("pulzar-ntos").join("symbols"))
        .context("this machine has no cache directory; name one with --cache")
}

#[cfg(test)]
mod tests {
    //! The signature is spelled as a symbol server spells it, and the path is
    //! made of the three things that identify a file.

    use super::{Identity, signature};

    #[test]
    fn a_guid_is_spelled_in_the_order_it_is_read_and_the_age_without_padding() {
        // {01234567-89AB-CDEF-0123-456789ABCDEF}, as a debug directory holds it:
        // the first three fields little-endian.
        let guid = [
            0x67, 0x45, 0x23, 0x01, 0xAB, 0x89, 0xEF, 0xCD, 0x01, 0x23, 0x45, 0x67, 0x89, 0xAB,
            0xCD, 0xEF,
        ];
        assert_eq!(signature(guid, 1), "0123456789ABCDEF0123456789ABCDEF1");
        assert_eq!(signature(guid, 0x1A), "0123456789ABCDEF0123456789ABCDEF1A");
    }

    #[test]
    fn a_server_keeps_the_file_under_its_name_and_signature() {
        let identity = Identity {
            name: "ntkrnlmp.pdb".to_owned(),
            signature: "0123456789ABCDEF0123456789ABCDEF1".to_owned(),
        };
        assert_eq!(
            identity.url("https://example.test/symbols/"),
            "https://example.test/symbols/ntkrnlmp.pdb/0123456789ABCDEF0123456789ABCDEF1/ntkrnlmp.pdb"
        );
    }

    #[test]
    fn bytes_that_are_not_a_kernel_name_no_symbols() {
        assert!(Identity::of(b"MZ not a kernel").is_err());
        assert!(Identity::of(&[]).is_err());
    }
}
