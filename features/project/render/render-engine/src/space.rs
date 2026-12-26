use std::path::Path;

/// Space available to this user on the actual output volume. The check is
/// advisory. A later write can still fail (quota, another job, unplugging).
pub(crate) fn require(folder: &Path, bytes: u64) -> Result<(), String> {
    #[cfg(unix)]
    {
        let stat = rustix::fs::statvfs(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let free = stat.f_bavail.saturating_mul(stat.f_frsize);
        if free < bytes {
            return Err(format!(
                "{}: not enough space ({bytes} bytes needed, {free} available)",
                folder.display()
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = (folder, bytes);
    Ok(())
}

/// PCM plus a block for the header and rounding.
pub(crate) fn wav(frames: u64, format: render::Format) -> u64 {
    let channels = match format.channels {
        render::Channels::Mono => 1,
        render::Channels::Stereo => 2,
    };
    let bytes = match format.sample {
        render::Sample::Int16 => 2,
        render::Sample::Int24 => 3,
        render::Sample::Int32 | render::Sample::Float32 => 4,
    };
    frames.saturating_mul(channels * bytes).saturating_add(4096)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn insufficient_space_names_the_destination_and_both_sizes() {
        let dir = tempfile::tempdir().unwrap();
        require(dir.path(), 1).unwrap();
        let why = require(dir.path(), u64::MAX).unwrap_err();
        assert!(why.contains(&dir.path().display().to_string()));
        assert!(why.contains("needed") && why.contains("available"));
    }
}
