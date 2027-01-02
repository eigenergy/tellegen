//! Named files that cross the browser boundary in one buffer.

use std::sync::Arc;

use powerio::ArtifactPath;

pub(crate) const MAX_FILES: usize = 4096;

/// A path and its contents.
pub(crate) type File = (ArtifactPath, Arc<[u8]>);

/// The files of N names, as a JSON array, and N+1 offsets into `bytes`.
pub(crate) fn unpack(names_json: &str, offsets: &[u32], bytes: &[u8]) -> Result<Vec<File>, String> {
    let names: Vec<String> = serde_json::from_str(names_json).map_err(|e| e.to_string())?;
    if names.len() > MAX_FILES
        || offsets.len() != names.len() + 1
        || offsets.first() != Some(&0)
        || offsets.last().copied().map(|n| n as usize) != Some(bytes.len())
        || offsets.windows(2).any(|w| w[0] > w[1])
    {
        return Err("invalid file collection offsets or entry count".into());
    }
    names
        .iter()
        .zip(offsets.windows(2))
        .map(|(name, span)| {
            Ok((
                ArtifactPath::new(name).map_err(|e| e.to_string())?,
                Arc::from(&bytes[span[0] as usize..span[1] as usize]),
            ))
        })
        .collect()
}
