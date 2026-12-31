//! Hashing algorithm selector for `ХешированиеДанных`.

use crate::ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
    Crc32,
}

impl HashAlgorithm {
    pub fn from_enum_name(name: &str) -> Option<Self> {
        match ops::lower_name(name).as_str() {
            "md5" => Some(Self::Md5),
            "sha1" | "sha-1" => Some(Self::Sha1),
            "sha256" | "sha-256" => Some(Self::Sha256),
            "sha384" | "sha-384" => Some(Self::Sha384),
            "sha512" | "sha-512" => Some(Self::Sha512),
            "crc32" | "crc-32" => Some(Self::Crc32),
            _ => None,
        }
    }
}
