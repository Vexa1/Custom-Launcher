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
    ExtendedKeyUsagePurpose, IsCa, KeyIdMethod, KeyPair, KeyUsagePurpose,
};
use rsa::RsaPrivateKey;
use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use time::{Duration as TimeSpan, OffsetDateTime};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// Common name macOS shows next to the certificate in Keychain Access.
pub const CA_COMMON_NAME: &str = "CREBLOX Asset Proxy CA";
pub const CA_CERT_FILE: &str = "creblox-proxy-ca.pem";
pub const CA_KEY_FILE: &str = "creblox-proxy-ca.key";
pub const CA_META_FILE: &str = "creblox-proxy-ca.json";

/// Root lifetime: ten years. Apple's 398-day cap applies to certificates issued under the roots
/// macOS ships, not to a root the user installs, and a long root life is what keeps the one-time
/// administrator approval from becoming an annual one.
const CA_VALIDITY_DAYS: i64 = 3650;
/// Leaf lifetime, 825 days: Roblox validates against its own CA file rather than Apple's policy,
/// and this is the shape a working local proxy uses.
pub const LEAF_VALIDITY_DAYS: i64 = 825;
/// Every certificate starts a few minutes in the past, so a Mac whose clock is slightly behind
/// still sees it as already valid.
const BACKDATE_MINUTES: i64 = 5;
/// Replace the root long before it expires, so the user is never surprised mid-session.
const ROTATE_AFTER_SECS: u64 = 1_825 * 24 * 60 * 60;
/// Bumped when the shape of what this module writes changes, so a root from an older program is
/// replaced instead of reused. Version 2 (0.5.111) is RSA-2048, and its leaves name the host
/// instead of repeating the authority's subject.
const META_VERSION: u32 = 2;
/// Every key this module writes is RSA-2048: the shortest key both ring and the TLS stack inside
/// the Roblox client accept, and the one the intercepted handshakes were tested against.
const RSA_BITS: usize = 2048;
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
    /// The name the certificate was issued for: its CN and its only SAN.
    host: String,
    /// The root certificate it was signed under, byte for byte.
    ///
    /// A cached leaf is reused only while it was issued by the root this process serves. A root
    /// replacement drops the whole cache with the old authority, and this check makes that
    /// explicit: the leaf's CN, issuer and key identifiers all belong to that one root.
    issuer: Vec<u8>,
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
    /// One key for every leaf, made the first time a host is signed.
    ///
    /// A certificate, not its key, binds the host, so a shared key is enough; generating an
    /// RSA key per host would put a keygen in the handshake path for every new host.
    leaf_key: Mutex<Option<KeyPair>>,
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

/// The validity window every certificate this module issues gets: a few minutes in the past, so
/// a slow clock cannot make it "not yet valid", and `days` into the future.
fn validity(days: i64) -> (OffsetDateTime, OffsetDateTime) {
    let now = OffsetDateTime::now_utc();
    (
        now - TimeSpan::minutes(BACKDATE_MINUTES),
        now + TimeSpan::days(days),
    )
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

/// The subject of a host leaf: the host itself.
///
/// This must never repeat the authority's subject. A depth-zero certificate whose subject equals
/// its issuer is treated as self-signed by OpenSSL (error 18) before the chain is ever built,
/// which is the `self-signed certificate` Roblox's bundled TLS stack reported while the chain
/// itself was fine. The key that signs the leaf is the authority's; only the name is the host's.
fn leaf_dn(host: &str) -> DistinguishedName {
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, host);
    dn.push(DnType::OrganizationName, "CREBLOX");
    dn
}

/// A fresh RSA-2048 key as PKCS#8, ready for rcgen to sign with.
///
/// ring can sign with RSA but cannot generate a key, and building aws-lc-rs for a macOS target
/// from another host is not an option here, so the key is generated by `rsa` and loaded back
/// through rcgen: RFC 5958 version 1, exactly the form ring accepts.
fn rsa_key() -> Result<KeyPair, String> {
    let mut rng = rand::rngs::OsRng;
    let private =
        RsaPrivateKey::new(&mut rng, RSA_BITS).map_err(|e| format!("RSA-{RSA_BITS} key: {e}"))?;
    let pem = private
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|e| format!("RSA key encoding: {e}"))?;
    KeyPair::from_pem(pem.as_str()).map_err(|e| format!("RSA key: {e}"))
}

fn ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = dn();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    // digitalSignature beside the signing usages: the TLSA/OSCP style verifiers that demand it
    // accept the root, and it costs nothing for a certificate that only ever signs.
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    // rcgen always writes a SubjectKeyIdentifier, derived with this method. The leaf's
    // AuthorityKeyIdentifier is derived from the same key, so the two point at each other.
    params.key_identifier_method = KeyIdMethod::Sha256;
    let (from, until) = validity(CA_VALIDITY_DAYS);
    params.not_before = from;
    params.not_after = until;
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
                .filter(|m| m.version == META_VERSION)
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
            version: META_VERSION,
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
            leaf_key: Mutex::new(None),
        })
    }

    fn create(dir: &Path) -> Result<Self, String> {
        let key = rsa_key()?;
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
            leaf_key: Mutex::new(None),
        })
    }

    /// A leaf for one host, signed by this root. Cached per host.
    pub fn leaf(&self, host: &str) -> Result<Arc<Leaf>, String> {
        let mut cache = self.leaves.lock().map_err(|_| "leaf cache".to_string())?;
        if let Some(leaf) = cache.get(host) {
            if leaf.host == host && leaf.issuer.as_slice() == self.cert_der.as_ref() {
                return Ok(Arc::clone(leaf));
            }
        }
        let mut slot = self.leaf_key.lock().map_err(|_| "leaf key".to_string())?;
        if slot.is_none() {
            *slot = Some(rsa_key()?);
        }
        let key = slot.as_ref().ok_or("leaf key")?;
        let mut params =
            CertificateParams::new(vec![host.to_string()]).map_err(|e| format!("leaf: {e}"))?;
        params.distinguished_name = leaf_dn(host);
        // CA:FALSE, written explicitly and critical, rather than omitted entirely.
        params.is_ca = IsCa::ExplicitNoCa;
        // digitalSignature for ECDHE_RSA and keyEncipherment for the RSA key exchange: the two
        // usages a TLS server certificate is expected to carry.
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.key_identifier_method = KeyIdMethod::Sha256;
        // An AuthorityKeyIdentifier naming the root's key identifier, which is what lets a
        // verifier pick the right issuer out of a CA file holding hundreds of roots.
        params.use_authority_key_identifier_extension = true;
        let (from, until) = validity(LEAF_VALIDITY_DAYS);
        params.not_before = from;
        params.not_after = until;
        let cert = params
            .signed_by(key, &self.issuer, &self.key)
            .map_err(|e| format!("leaf: {e}"))?;
        let leaf = Arc::new(Leaf {
            host: host.to_string(),
            issuer: self.cert_der.as_ref().to_vec(),
            chain: vec![cert.der().clone(), self.cert_der.clone()],
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        });
        drop(slot);
        if cache.len() >= LEAF_CACHE_CAP {
            cache.clear();
        }
        cache.insert(host.to_string(), Arc::clone(&leaf));
        Ok(leaf)
    }

    pub fn cert_der(&self) -> CertificateDer<'static> {
        self.cert_der.clone()
    }

}

/// This machine's root certificate, read from disk without creating or rotating anything.
///
/// Used by the Hosts-redirect self-test, which must trust the same root Roblox does without
/// touching the CA files of a proxy that is off.
pub fn root_der(data_dir: &Path) -> Option<CertificateDer<'static>> {
    let pem = fs::read_to_string(data_dir.join(CA_CERT_FILE)).ok()?;
    pem_certificate_der(&pem)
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

/// Every certificate body in a PEM document, whitespace removed, so a saved file and a
/// `security find-certificate -p` listing (which wraps at 64 columns) compare equal.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn pem_block_bodies(pem: &str) -> Vec<String> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(BEGIN) {
        let after = &rest[start + BEGIN.len()..];
        let Some(end) = after.find(END) else { break };
        let body: String = after[..end].chars().filter(|c| !c.is_whitespace()).collect();
        if !body.is_empty() {
            out.push(body);
        }
        rest = &after[end + END.len()..];
    }
    out
}

/// Whether a `security find-certificate -p` listing holds the certificate in `cert_pem` itself,
/// rather than another certificate that happens to share the same common name.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn listing_holds(cert_pem: &str, listing: &str) -> bool {
    let Some(ours) = pem_block_bodies(cert_pem).into_iter().next() else {
        return false;
    };
    pem_block_bodies(listing).iter().any(|body| *body == ours)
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
        // The keychain can hold more than one certificate with our common name: a root from an
        // older build stays behind when the root is replaced. Presence is therefore not proof,
        // and reporting it as trust is how a card says "Trusted" for a certificate that is not
        // the one being served. The certificate macOS holds has to be this machine's current one.
        let Ok(saved) = fs::read_to_string(&self.cert_path) else {
            return Ok(false);
        };
        let out = std::process::Command::new("/usr/bin/security")
            .args([
                "find-certificate",
                "-c",
                CA_COMMON_NAME,
                "-p",
                "/Library/Keychains/System.keychain",
            ])
            .output()
            .map_err(|e| format!("security could not run: {e}"))?;
        if !out.status.success() {
            return Ok(false);
        }
        let listing = String::from_utf8_lossy(&out.stdout);
        Ok(listing_holds(&saved, &listing))
    }

    fn install(&self, cert_path: &Path) -> Result<(), String> {
        // Any CREBLOX root already in the keychain is removed first, so the keychain ends up with
        // exactly the certificate this build serves: after a root replacement the old one would
        // otherwise stay trusted beside the new one, and only the new one has a key on this Mac.
        let script = "on run argv
do shell script \"for i in 1 2 3 4; do /usr/bin/security delete-certificate -c 'CREBLOX Asset Proxy CA' /Library/Keychains/System.keychain >/dev/null 2>&1 || break; done; /usr/bin/security add-trusted-cert -d -r trustRoot -p ssl -k /Library/Keychains/System.keychain \" & quoted form of item 1 of argv with administrator privileges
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

/// Whether the saved root was written by an older program, so the next
/// [`Authority::load_or_create`] will replace it.
pub fn root_is_stale(dir: &Path) -> bool {
    if !dir.join(CA_CERT_FILE).is_file() {
        return false;
    }
    match fs::read_to_string(dir.join(CA_META_FILE)) {
        Ok(text) => serde_json::from_str::<Meta>(&text)
            .map(|meta| meta.version != META_VERSION)
            .unwrap_or(true),
        Err(_) => true,
    }
}

/// Removes a trusted root that this build is about to replace.
///
/// Once the new root is written the old private key is gone, so a certificate still trusted in the
/// keychain can never sign again and only makes the trust state ambiguous. Call this before
/// [`Authority::load_or_create`], while the old certificate is still the one on disk. A refused or
/// failed removal is not fatal: installing the new certificate removes the old one as well.
pub fn retire_stale_root(dir: &Path, keychain: &dyn Keychain) {
    if !root_is_stale(dir) {
        return;
    }
    if keychain.trusted().unwrap_or(false) {
        let _ = keychain.remove();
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
