//! The per-machine root certificate and the leaf certificates it signs.
//!
//! Roblox is only ever decrypted through a certificate this machine issued for that one host;
//! the private key of the root never leaves `~/Library/Application Support/CREBLOX/` and is
//! written with mode 0600. A root older than [`ROTATE_AFTER_SECS`] is replaced on the next
//! start; macOS trusts it by name, so a new root needs one approval, exactly like the first.
//!
//! Trust lives in the System keychain and is only changed after an explicit warning in the UI
//! (`add-trusted-cert` runs through `osascript` with administrator privileges). [`Keychain`] is
//! a trait so the trust lifecycle can be tested on a machine that has no keychain at all.
//!
//! The saved root certificate is kept byte for byte: it is the anchor macOS was asked to trust,
//! so it is what the chain serves. Signing a leaf needs the same key and subject, which are
//! rebuilt from the saved key file without parsing the certificate.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, date_time_ymd,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// Common name macOS shows next to the certificate in Keychain Access.
pub const CA_COMMON_NAME: &str = "CREBLOX Asset Proxy CA";
pub const CA_CERT_FILE: &str = "creblox-proxy-ca.pem";
pub const CA_KEY_FILE: &str = "creblox-proxy-ca.key";
pub const CA_META_FILE: &str = "creblox-proxy-ca.json";

/// Root lifetime. macOS rejects certificates valid for longer than 398 days.
const CA_VALIDITY_DAYS: i64 = 397;
/// Leaf lifetime. Short enough that a leaked leaf key stops being useful quickly, and well
/// under the 398-day cap every Apple TLS stack enforces.
pub const LEAF_VALIDITY_DAYS: i64 = 90;
/// Replace the root before it expires, so the user is never surprised mid-session.
const ROTATE_AFTER_SECS: u64 = 300 * 24 * 60 * 60;
/// One entry per intercepted host; a real session touches a few dozen.
const LEAF_CACHE_CAP: usize = 96;

/// Whether macOS trusts the root right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trust {
    /// No certificate to trust yet.
    #[default]
    Absent,
    /// The certificate exists; macOS does not trust it.
    Untrusted,
    Trusted,
    /// The keychain could not be asked (an error, or not macOS).
    Unknown,
}

impl Trust {
    pub fn label(self) -> &'static str {
        match self {
            Self::Absent => "No certificate yet",
            Self::Untrusted => "Not trusted",
            Self::Trusted => "Trusted",
            Self::Unknown => "Trust unknown",
        }
    }
}

/// What the certificate card shows.
#[derive(Clone, Debug, Default)]
pub struct CaStatus {
    pub trust: Trust,
    pub cert_path: Option<PathBuf>,
    /// Set when removal was asked for and macOS still trusts the root.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub removal_failed: bool,
    pub error: Option<String>,
}

/// One leaf certificate and its key, ready for rustls.
pub struct Leaf {
    pub chain: Vec<CertificateDer<'static>>,
    pub key: PrivateKeyDer<'static>,
}

impl std::fmt::Debug for Leaf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Leaf").field("chain", &self.chain.len()).finish()
    }
}

/// The local authority. Cheap to share through an `Arc`.
pub struct Authority {
    /// The exact certificate that macOS was asked to trust.
    cert_der: CertificateDer<'static>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub cert_pem: String,
    issuer: Certificate,
    key: KeyPair,
    /// Host to leaf, so one handshake per host is signed instead of one per connection.
    leaves: Mutex<HashMap<String, Arc<Leaf>>>,
}

impl std::fmt::Debug for Authority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authority").finish_non_exhaustive()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Civil date `days_from_now` days from today, as rcgen's `date_time_ymd` takes it.
fn ymd(days_from_now: i64) -> (i32, u8, u8) {
    let mut days = (now_secs() / 86_400) as i64 + days_from_now;
    let mut year = 1970i32;
    loop {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let len = if leap { 366 } else { 365 };
        if days < len {
            break;
        }
        days -= len;
        year += 1;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let months = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1u8;
    for len in months {
        if days < len {
            break;
        }
        days -= len;
        month = month.saturating_add(1);
    }
    (year, month, days as u8 + 1)
}

/// The validity window every certificate this module issues gets.
fn validity(days: i64) -> ((i32, u8, u8), (i32, u8, u8)) {
    (ymd(-1), ymd(days))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Meta {
    version: u32,
    created_at: u64,
}

fn dn() -> DistinguishedName {
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, CA_COMMON_NAME);
    dn.push(DnType::OrganizationName, "CREBLOX");
    dn
}

fn ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = dn();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let (from, until) = validity(CA_VALIDITY_DAYS);
    params.not_before = date_time_ymd(from.0, from.1, from.2);
    params.not_after = date_time_ymd(until.0, until.1, until.2);
    params
}

impl Authority {
    /// Loads this machine's root, creating it the first time and replacing an old one.
    pub fn load_or_create(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        let cert_path = dir.join(CA_CERT_FILE);
        let key_path = dir.join(CA_KEY_FILE);
        let meta_path = dir.join(CA_META_FILE);
        if let (Ok(cert_pem), Ok(key_pem), Ok(meta_text)) = (
            fs::read_to_string(&cert_path),
            fs::read_to_string(&key_path),
            fs::read_to_string(&meta_path),
        ) {
            let fresh = serde_json::from_str::<Meta>(&meta_text)
                .ok()
                .filter(|m| m.version == 1)
                .map(|m| now_secs().saturating_sub(m.created_at) < ROTATE_AFTER_SECS)
                .unwrap_or(false);
            if fresh {
                if let Some(authority) = Self::from_saved(&cert_pem, &key_pem) {
                    // A key another process could read is not acceptable, even if it loaded.
                    tighten_key(&key_path)?;
                    return Ok(authority);
                }
            }
            // A stale or unreadable pair is replaced below; the old key is never reused.
            let _ = fs::remove_file(&key_path);
        }
        let authority = Self::create(dir)?;
        let meta = Meta {
            version: 1,
            created_at: now_secs(),
        };
        if let Ok(text) = serde_json::to_string(&meta) {
            if let Err(e) = atomic_write(&meta_path, text.as_bytes(), false) {
                return Err(format!("could not write {}: {e}", meta_path.display()));
            }
        }
        Ok(authority)
    }

    /// Rebuilds the signer from the saved key and the saved certificate.
    ///
    /// The certificate itself is never re-issued: the saved DER is the trust anchor. Only the
    /// issuer identity (same common name, same public key) is rebuilt, which is what a leaf's
    /// issuer field and signature need.
    fn from_saved(cert_pem: &str, key_pem: &str) -> Option<Self> {
        if !cert_pem.contains("BEGIN CERTIFICATE") {
            return None;
        }
        let key = KeyPair::from_pem(key_pem).ok()?;
        let issuer = ca_params().self_signed(&key).ok()?;
        Some(Self {
            cert_der: pem_certificate_der(cert_pem)?,
            cert_pem: cert_pem.to_string(),
            issuer,
            key,
            leaves: Mutex::new(HashMap::new()),
        })
    }

    fn create(dir: &Path) -> Result<Self, String> {
        let key = KeyPair::generate().map_err(|e| format!("root key: {e}"))?;
        let key_pem = key.serialize_pem();
        let cert = ca_params()
            .self_signed(&key)
            .map_err(|e| format!("root certificate: {e}"))?;
        let cert_pem = cert.pem();
        atomic_write(&dir.join(CA_KEY_FILE), key_pem.as_bytes(), true)?;
        atomic_write(&dir.join(CA_CERT_FILE), cert_pem.as_bytes(), false)?;
        Ok(Self {
            cert_der: cert.der().clone(),
            cert_pem,
            issuer: cert,
            key,
            leaves: Mutex::new(HashMap::new()),
        })
    }

    /// A leaf for one host, signed by this root. Cached per host.
    pub fn leaf(&self, host: &str) -> Result<Arc<Leaf>, String> {
        if let Ok(cache) = self.leaves.lock() {
            if let Some(leaf) = cache.get(host) {
                return Ok(Arc::clone(leaf));
            }
        }
        let key = KeyPair::generate().map_err(|e| format!("leaf key: {e}"))?;
        let mut params =
            CertificateParams::new(vec![host.to_string()]).map_err(|e| format!("leaf: {e}"))?;
        params.distinguished_name = dn();
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let (from, until) = validity(LEAF_VALIDITY_DAYS);
        params.not_before = date_time_ymd(from.0, from.1, from.2);
        params.not_after = date_time_ymd(until.0, until.1, until.2);
        let cert = params
            .signed_by(&key, &self.issuer, &self.key)
            .map_err(|e| format!("leaf: {e}"))?;
        let leaf = Arc::new(Leaf {
            chain: vec![cert.der().clone(), self.cert_der.clone()],
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        });
        if let Ok(mut cache) = self.leaves.lock() {
            if cache.len() >= LEAF_CACHE_CAP {
                cache.clear();
            }
            cache.insert(host.to_string(), Arc::clone(&leaf));
        }
        Ok(leaf)
    }

    pub fn cert_der(&self) -> CertificateDer<'static> {
        self.cert_der.clone()
    }
}

/// The DER bytes of the first certificate in a PEM bundle.
fn pem_certificate_der(pem: &str) -> Option<CertificateDer<'static>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let start = pem.find(BEGIN)? + BEGIN.len();
    let end = pem[start..].find(END)? + start;
    let bytes: Vec<u8> = pem[start..end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .bytes()
        .collect();
    let der = base64_decode(&bytes)?;
    Some(CertificateDer::from(der))
}

/// Standard base64, kept here so the app does not need a crate only for a PEM header.
fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut accum = 0u32;
    let mut bits = 0u8;
    for &b in input {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        accum = (accum << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accum >> bits) as u8);
            accum &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Writes a file through a temporary name so a crash never leaves half a key on disk.
fn atomic_write(path: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if private { 0o600 } else { 0o644 })
            .open(&tmp)
            .map_err(|e| format!("could not create {}: {e}", tmp.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        file.sync_all().ok();
    }
    #[cfg(not(unix))]
    {
        fs::write(&tmp, bytes).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        let _ = private;
    }
    fs::rename(&tmp, path).map_err(|e| format!("could not move {} into place: {e}", path.display()))
}

#[cfg(unix)]
fn tighten_key(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = fs::metadata(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    if meta.permissions().mode() & 0o777 != 0o600 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("could not protect {}: {e}", path.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn tighten_key(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// The place the root is trusted. A trait so the lifecycle has a test double.
pub trait Keychain: Send + Sync {
    fn trusted(&self) -> Result<bool, String>;
    /// Asks for administrator approval; only called after the UI showed its warning.
    fn install(&self, cert_path: &Path) -> Result<(), String>;
    fn remove(&self) -> Result<(), String>;
}

/// macOS' System keychain, through `security` and one `osascript` approval prompt.
pub struct SystemKeychain {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub cert_path: PathBuf,
}

#[cfg(target_os = "macos")]
impl Keychain for SystemKeychain {
    fn trusted(&self) -> Result<bool, String> {
        let out = std::process::Command::new("/usr/bin/security")
            .args([
                "find-certificate",
                "-c",
                CA_COMMON_NAME,
                "/Library/Keychains/System.keychain",
            ])
            .output()
            .map_err(|e| format!("security could not run: {e}"))?;
        Ok(out.status.success())
    }

    fn install(&self, cert_path: &Path) -> Result<(), String> {
        let script = "on run argv
do shell script \"/usr/bin/security add-trusted-cert -d -r trustRoot -p ssl -k /Library/Keychains/System.keychain \" & quoted form of item 1 of argv with administrator privileges
end run";
        let out = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", script, &cert_path.display().to_string()])
            .output()
            .map_err(|e| format!("osascript could not run: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(if err.contains("-128") {
                "the administrator prompt was cancelled".to_string()
            } else {
                format!("macOS refused the certificate: {}", err.trim())
            })
        }
    }

    fn remove(&self) -> Result<(), String> {
        // `delete-certificate` wants a SHA-1, which `find-certificate -Z` prints. Asking for it
        // first keeps the AppleScript one approval prompt instead of two.
        let script = "on run argv\nset theId to do shell script \"/usr/bin/security find-certificate -c \" & quoted form of item 1 of argv & \" -Z /Library/Keychains/System.keychain | /usr/bin/awk '/SHA-1/ {print $4}'\"\nif theId is \"\" then return\ndo shell script \"/usr/bin/security delete-certificate -Z \" & quoted form of theId & \" /Library/Keychains/System.keychain\" with administrator privileges\nend run";
        let out = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", script, CA_COMMON_NAME])
            .output()
            .map_err(|e| format!("osascript could not run: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(if err.contains("-128") {
                "the administrator prompt was cancelled".to_string()
            } else {
                format!("macOS did not remove the certificate: {}", err.trim())
            })
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl Keychain for SystemKeychain {
    fn trusted(&self) -> Result<bool, String> {
        Err("the macOS keychain is not available on this platform".to_string())
    }

    fn install(&self, _cert_path: &Path) -> Result<(), String> {
        Err("certificates can only be trusted on macOS".to_string())
    }

    fn remove(&self) -> Result<(), String> {
        Err("certificates can only be removed on macOS".to_string())
    }
}

/// Reads the trust state without changing anything.
pub fn status(data_dir: &Path, keychain: &dyn Keychain) -> CaStatus {
    let cert_path = data_dir.join(CA_CERT_FILE);
    if !cert_path.is_file() {
        return CaStatus {
            trust: Trust::Absent,
            cert_path: None,
            removal_failed: false,
            error: None,
        };
    }
    match keychain.trusted() {
        Ok(true) => CaStatus {
            trust: Trust::Trusted,
            cert_path: Some(cert_path),
            removal_failed: false,
            error: None,
        },
        Ok(false) => CaStatus {
            trust: Trust::Untrusted,
            cert_path: Some(cert_path),
            removal_failed: false,
            error: None,
        },
        Err(e) => CaStatus {
            trust: Trust::Unknown,
            cert_path: Some(cert_path),
            removal_failed: false,
            error: Some(e),
        },
    }
}

/// Trusts the root. The caller must have shown the warning first.
pub fn trust(data_dir: &Path, keychain: &dyn Keychain) -> Result<(), String> {
    let status = status(data_dir, keychain);
    let Some(cert_path) = status.cert_path else {
        return Err("no certificate has been created yet".to_string());
    };
    keychain.install(&cert_path)
}

/// Removes the root from the keychain and deletes the local files.
///
/// The local key is only deleted once macOS no longer trusts the root: a key whose certificate
/// is still trusted would be worse than leaving both in place. If macOS cannot be asked, the
/// files stay and the caller is told.
pub fn remove(data_dir: &Path, keychain: &dyn Keychain) -> Result<(), String> {
    let still_trusted = match keychain.trusted() {
        Ok(true) => {
            keychain.remove()?;
            keychain.trusted().unwrap_or(true)
        }
        Ok(false) => false,
        Err(e) => return Err(format!("could not check the certificate: {e}")),
    };
    if still_trusted {
        return Err("macOS still trusts the certificate".to_string());
    }
    for name in [CA_CERT_FILE, CA_KEY_FILE, CA_META_FILE] {
        let path = data_dir.join(name);
        if path.exists() {
            fs::remove_file(&path)
                .map_err(|e| format!("could not delete {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// A keychain double for the VM tests: it remembers trust and can refuse work.
#[derive(Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct FakeKeychain {
    pub trusted: Mutex<bool>,
    pub fail_remove: Mutex<bool>,
    pub installs: Mutex<u32>,
}

impl Keychain for FakeKeychain {
    fn trusted(&self) -> Result<bool, String> {
        Ok(self.trusted.lock().map(|v| *v).unwrap_or(false))
    }

    fn install(&self, path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Err("certificate file missing".to_string());
        }
        *self.installs.lock().map_err(|_| "lock".to_string())? += 1;
        *self.trusted.lock().map_err(|_| "lock".to_string())? = true;
        Ok(())
    }

    fn remove(&self) -> Result<(), String> {
        if *self.fail_remove.lock().map_err(|_| "lock".to_string())? {
            return Err("keychain refused".to_string());
        }
        *self.trusted.lock().map_err(|_| "lock".to_string())? = false;
        Ok(())
    }
}
