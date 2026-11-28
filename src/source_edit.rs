use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// Temporarily insert a known block for one build, preserving unrelated source edits.
pub(crate) struct SourceEdit {
    file: PathBuf,
    block: String,
    original: &'static str,
    marker: &'static str,
    active: bool,
}

fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(bytes)?;
    temp.persist(path)?;
    Ok(())
}

impl SourceEdit {
    pub(crate) fn insert(
        root: &Path,
        relative: &str,
        marker: &'static str,
        block: String,
        locate: impl FnOnce(&str) -> Option<usize>,
    ) -> Result<Option<Self>, String> {
        Self::edit(root, relative, marker, block, "", locate)
    }

    pub(crate) fn edit(
        root: &Path,
        relative: &str,
        marker: &'static str,
        block: String,
        original: &'static str,
        locate: impl FnOnce(&str) -> Option<usize>,
    ) -> Result<Option<Self>, String> {
        let file = root.join(relative);
        if !file.is_file() {
            return Ok(None);
        }
        let file = file.canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
            return Ok(None);
        }
        let mut source = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        if !source.contains(&block) {
            if source.contains(marker) {
                return Ok(None);
            }
            let Some(at) = locate(&source) else {
                return Ok(None);
            };
            if !source[at..].starts_with(original) {
                return Ok(None);
            }
            source.replace_range(at..at + original.len(), &block);
            replace(&file, source.as_bytes())
                .map_err(|e| format!("Preparing {}: {e}", file.display()))?;
        }
        Ok(Some(Self {
            file,
            block,
            original,
            marker,
            active: true,
        }))
    }
    pub(crate) fn restore(&mut self) -> Result<(), String> {
        if self.active {
            let source = fs::read_to_string(&self.file).map_err(|e| e.to_string())?;
            if source.contains(&self.block) {
                replace(
                    &self.file,
                    source.replacen(&self.block, self.original, 1).as_bytes(),
                )
                .map_err(|e| format!("Restoring {}: {e}", self.file.display()))?;
            } else if source.contains(self.marker) {
                return Err(format!(
                    "Source changed during compilation. Check {}.",
                    self.file.display()
                ));
            }
            self.active = false;
        }
        Ok(())
    }
}
impl Drop for SourceEdit {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}
