use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

use language::tr;
use sha2::{Digest, Sha256};

use crate::{UpdateError, Web, WebError, source::Package};

const PART: &str = ".part";

fn part_of(target: &Path) -> PathBuf {
    let mut name = OsString::from(target);
    name.push(PART);
    name.into()
}

/// Writes the package next to `target` and gives it that name once its digest is right. What came
/// before a line broke stays, and the next call asks for the rest. `progress` gets the bytes that
/// are there.
pub(crate) fn download(
    package: &Package,
    target: &Path,
    web: &dyn Web,
    progress: &mut dyn FnMut(u64),
) -> Result<(), UpdateError> {
    let part = part_of(target);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&part)?;
    if file.metadata()?.len() > package.size {
        file.set_len(0)?;
    }
    let mut digest = Sha256::new();
    let mut size = digest_rest(&mut file, &mut digest)?;
    progress(size);

    if size < package.size {
        let answer = match web.get(&package.address, size) {
            Err(WebError::Status(_, 416)) if size > 0 => web.get(&package.address, 0),
            answer => answer,
        }?;
        if !answer.is_rest {
            file.set_len(0)?;
            file.rewind()?;
            digest = Sha256::new();
            size = 0;
        }
        // One byte more than there should be shows that the file is another one.
        let mut body = answer.body.take(package.size - size + 1);
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = body
                .read(&mut buffer)
                .map_err(|error| WebError::Failed(package.address.clone(), error.to_string()))?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            digest.update(&buffer[..read]);
            size += read as u64;
            progress(size.min(package.size));
        }
        if size < package.size {
            let problem = tr!("the answer ended too early").to_string();
            return Err(WebError::Failed(package.address.clone(), problem).into());
        }
    }
    if size != package.size || hexadecimal(&digest.finalize()) != package.sha256 {
        fs::remove_file(&part)?;
        return Err(UpdateError::Damaged);
    }
    file.sync_all()?;
    fs::rename(part, target)?;
    Ok(())
}

fn digest_rest(file: &mut File, digest: &mut Sha256) -> io::Result<u64> {
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(size);
        }
        digest.update(&buffer[..read]);
        size += read as u64;
    }
}

pub(crate) fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
