use lens_core::Result;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new() -> Result<Self> {
        Self::in_dir(&env::temp_dir())
    }

    pub(crate) fn in_dir(parent: &Path) -> Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = parent.join(format!(".lens-{}-{stamp}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn publish(output: &Path, bytes: &[u8]) -> Result<()> {
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::other("Missing output directory"))?;
    fs::create_dir_all(parent)?;
    let tmp = Scratch::in_dir(parent)?;
    let path = tmp.0.join("output");
    fs::write(&path, bytes)?;
    fs::rename(path, output)?;
    Ok(())
}
