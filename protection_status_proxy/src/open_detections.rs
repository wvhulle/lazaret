use std::{
    ffi::OsString,
    fmt,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};
use zbus::Type;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct SignatureName(String);

impl From<String> for SignatureName {
    fn from(signature_name: String) -> Self {
        Self(signature_name)
    }
}

impl fmt::Display for SignatureName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct DetectedFile(Vec<u8>);

impl From<&Path> for DetectedFile {
    fn from(file_path: &Path) -> Self {
        Self(file_path.as_os_str().as_bytes().to_vec())
    }
}

impl From<DetectedFile> for PathBuf {
    fn from(detected_file: DetectedFile) -> Self {
        PathBuf::from(OsString::from_vec(detected_file.0))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
pub struct OpenDetection {
    pub signature: SignatureName,
    pub file: DetectedFile,
    pub last_seen: SystemTime,
}
