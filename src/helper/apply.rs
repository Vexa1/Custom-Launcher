//! One hosts file: what it is now, and how to change it so a failure cannot leave it broken.
//!
//! Every write goes to a temporary file in the same folder, is flushed, and is renamed over the
//! original, so a crash or a full disk leaves the old file intact rather than a cut-off one.
//! After the rename the file is read back and the expected outcome is checked; a write that did
//! not take is reported as a failure, never as success.

use super::hosts;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The file this exists to edit.
pub const SYSTEM: &str = "/etc/hosts";

#[derive(Clone, Debug)]
pub struct HostsFile {
    path: PathBuf,
}

impl HostsFile {
    pub fn system() -> Self {
        Self::at(SYSTEM)
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&self) -> Result<String, String> {
        std::fs::read_to_string(&self.path)
            .map_err(|e| format!("could not read {}: {e}", self.path.display()))
    }

    /// What the file says about our block, without changing it.
    pub fn state(&self) -> Result<hosts::Planted, String> {
        Ok(hosts::inspect(&self.read()?))
    }

    /// Adds the block, replacing any older one. `Ok(false)` means it was already exactly right.
    pub fn plant(&self) -> Result<bool, String> {
        self.plant_for(hosts::HOSTS)
    }

    /// [`plant`](Self::plant) for a checked subset of the verified hosts: what the app asks for
    /// after one of them fails its probe and must come out of the block.
    pub fn plant_for(&self, hosts: &[&str]) -> Result<bool, String> {
        let current = self.read()?;
        let wanted = hosts::plant_for(&current, hosts)?;
        if wanted == current {
            return Ok(false);
        }
        self.write(&wanted)?;
        // Read back: what the file says now is the only thing that counts as success.
        let after = self.read()?;
        match hosts::inspect(&after) {
            hosts::Planted::Present { hosts: present, .. } => {
                if hosts::points_at_us(&after) {
                    let want: Vec<String> = hosts.iter().map(|h| h.to_string()).collect();
                    if present != want {
                        return Err(format!(
                            "the block was written but names {} instead of {}; use Repair hosts file",
                            present.join(", "),
                            want.join(", ")
                        ));
                    }
                    Ok(true)
                } else {
                    Err(format!(
                        "the block was written but does not point at this Mac (it names {}); use Repair hosts file",
                        hosts.join(", ")
                    ))
                }
            }
            other => Err(format!(
                "the block was written but the file does not show it ({other:?}); use Repair hosts file"
            )),
        }
    }

    /// Removes every block of ours. `Ok(false)` means there was none.
    pub fn unplant(&self) -> Result<bool, String> {
        let current = self.read()?;
        if matches!(hosts::inspect(&current), hosts::Planted::Absent) {
            return Ok(false);
        }
        let wanted = hosts::unplant(&current)?;
        self.write(&wanted)?;
        match self.state()? {
            hosts::Planted::Absent => Ok(true),
            other => Err(format!(
                "the block was removed but the file still shows it ({other:?}); use Repair hosts file"
            )),
        }
    }

    /// Writes `text` atomically and puts the file's own mode back.
    fn write(&self, text: &str) -> Result<(), String> {
        let directory = self.path.parent().unwrap_or_else(|| Path::new("/"));
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "hosts".to_string());
        let temp = directory.join(format!(".{name}.creblox-tmp"));

        let mode = std::fs::metadata(&self.path).ok().map(|m| m.permissions());
        let result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&temp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            if let Some(mode) = mode {
                std::fs::set_permissions(&temp, mode)?;
            }
            std::fs::rename(&temp, &self.path)?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("could not write {}: {error}", self.path.display()));
        }
        Ok(())
    }
}
