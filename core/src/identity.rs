use crate::Result;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

pub type Fingerprint = [u8; 32];

/// A device's long-term key and self-signed certificate (both DER).
#[derive(Clone)]
pub struct Identity {
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new())?;
        // No host or user name: the certificate is visible to anyone who connects.
        params.distinguished_name = rcgen::DistinguishedName::new();
        params.distinguished_name.push(rcgen::DnType::CommonName, "tetherlink");
        let cert = params.self_signed(&key)?;
        Ok(Self { cert: cert.der().to_vec(), key: key.serialize_der() })
    }

    pub fn load_or_create(dir: &Path) -> Result<Self> {
        let (c, k) = (dir.join("device.crt"), dir.join("device.key"));
        match (fs::read(&c), fs::read(&k)) {
            (Ok(cert), Ok(key)) => return Ok(Self { cert, key }),
            (Err(a), Err(b))
                if a.kind() == std::io::ErrorKind::NotFound && b.kind() == std::io::ErrorKind::NotFound => {}
            // Never silently replace a half-present or unreadable identity.
            (Err(e), _) | (_, Err(e)) => return Err(e.into()),
        }
        fs::create_dir_all(dir)?;
        let id = Self::generate()?;
        write_private(&k, &id.key)?;
        write_private(&c, &id.cert)?;
        Ok(id)
    }

    pub fn fingerprint(&self) -> Fingerprint {
        fingerprint(&self.cert)
    }
}

pub fn fingerprint(cert_der: &[u8]) -> Fingerprint {
    Sha256::digest(cert_der).into()
}

pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persists_and_is_private() {
        let d = tempfile::tempdir().unwrap();
        let a = Identity::load_or_create(d.path()).unwrap();
        let b = Identity::load_or_create(d.path()).unwrap();
        assert_eq!(a.fingerprint(), b.fingerprint());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = fs::metadata(d.path().join("device.key")).unwrap().permissions().mode();
            assert_eq!(m & 0o777, 0o600);
        }
    }
    #[test]
    fn missing_half_is_an_error_not_a_new_identity() {
        let d = tempfile::tempdir().unwrap();
        Identity::load_or_create(d.path()).unwrap();
        fs::remove_file(d.path().join("device.crt")).unwrap();
        assert!(Identity::load_or_create(d.path()).is_err());
    }
}
