use crate::core::config::PrivacyConfig;
use crate::core::protocol::{ChannelBody, PeerId};
use crate::platform::windows::{
    dpapi_protect, dpapi_unprotect, replace_file_with_backup, restrict_profile_dir_acl,
};
use anyhow::{Context, Result, anyhow};
use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use ed25519_dalek::pkcs8::EncodePrivateKey;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use rcgen::{CertificateParams, KeyPair, PKCS_ED25519};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tracing::warn;

const HANDSHAKE_DOMAIN_TAG: &[u8] = b"LANECO_V2_TLS_BIND:";
const DISCOVERY_BEACON_DOMAIN_TAG: &[u8] = b"LANECO_DISCOVERY_V2:";
const ALPN_LANECO: &[u8] = b"laneco/2";
pub const TLS_EXPORTER_LABEL: &[u8] = b"EXPORTER-laneco-handshake-v2";
const DPAPI_KEY_MAGIC: &[u8] = b"LNECO_DP";

#[cfg(test)]
thread_local! {
    static CHANNEL_KDF_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeRole {
    Client,
    Server,
}

impl HandshakeRole {
    fn domain_bytes(self) -> &'static [u8] {
        match self {
            Self::Client => b"CLIENT:",
            Self::Server => b"SERVER:",
        }
    }
}

#[derive(Clone)]
pub struct NodeIdentity {
    signing_key: SigningKey,
    peer_id: PeerId,
}

impl NodeIdentity {
    /// Carga `identity.key` desde el perfil (protegido con DPAPI CurrentUser en Windows,
    /// migrando automáticamente claves heredadas de 32 bytes) o genera una identidad nueva.
    pub fn load_or_generate(profile_dir: &Path) -> Result<Self> {
        let _ = fs::create_dir_all(profile_dir);
        restrict_profile_dir_acl(profile_dir);
        Self::load_or_generate_with_dpapi(profile_dir, dpapi_protect, dpapi_unprotect)
    }

    fn load_or_generate_with_dpapi<Fp, Fu>(
        profile_dir: &Path,
        protect: Fp,
        unprotect: Fu,
    ) -> Result<Self>
    where
        Fp: Fn(&[u8]) -> Result<Vec<u8>>,
        Fu: Fn(&[u8]) -> Result<Vec<u8>>,
    {
        let key_path = profile_dir.join("identity.key");
        let backup_path = profile_dir.join("identity.key.bak");
        let signing_key = if key_path.exists() {
            match load_key_from_path(&key_path, &protect, &unprotect) {
                Ok(key) => key,
                Err(primary_err) if backup_path.exists() => {
                    warn!(
                        error = %primary_err,
                        backup = %backup_path.display(),
                        "identity.key primario dañado; intentando recuperación desde respaldo"
                    );
                    let recovered = load_key_from_path(&backup_path, &protect, &unprotect)
                        .with_context(|| {
                            format!(
                                "Fallo leyendo identidad primaria ({primary_err}) y respaldo {:?}",
                                backup_path
                            )
                        })?;
                    let mut raw_bytes = recovered.to_bytes();
                    if write_protected_identity_file_with_backup(
                        &key_path, &raw_bytes, &protect, false,
                    )
                    .is_err()
                    {
                        let _ = write_atomic_bytes_with_backup(&key_path, &raw_bytes, false);
                    }
                    raw_bytes.fill(0);
                    recovered
                }
                Err(err) => return Err(err),
            }
        } else if backup_path.exists() {
            warn!(
                backup = %backup_path.display(),
                "identity.key ausente; recuperando identidad desde respaldo .bak"
            );
            let recovered = load_key_from_path(&backup_path, &protect, &unprotect)?;
            let mut raw_bytes = recovered.to_bytes();
            if write_protected_identity_file_with_backup(&key_path, &raw_bytes, &protect, false)
                .is_err()
            {
                let _ = write_atomic_bytes_with_backup(&key_path, &raw_bytes, false);
            }
            raw_bytes.fill(0);
            recovered
        } else {
            let mut csprng = UnwrapErr(SysRng);
            let key = SigningKey::generate(&mut csprng);
            let mut raw_bytes = key.to_bytes();
            if let Err(err) = write_protected_identity_file(&key_path, &raw_bytes, &protect) {
                warn!(
                    error = %err,
                    path = %key_path.display(),
                    "DPAPI no disponible; guardando identity.key sin cifrar"
                );
                write_atomic_bytes(&key_path, &raw_bytes)?;
            }
            raw_bytes.fill(0);
            key
        };

        let pubkey = signing_key.verifying_key().to_bytes();
        let peer_id = PeerId::from_pubkey(&pubkey);
        Ok(Self {
            signing_key,
            peer_id,
        })
    }

    pub fn generate_ephemeral() -> Self {
        let mut csprng = UnwrapErr(SysRng);
        let signing_key = SigningKey::generate(&mut csprng);
        let pubkey = signing_key.verifying_key().to_bytes();
        let peer_id = PeerId::from_pubkey(&pubkey);
        Self {
            signing_key,
            peer_id,
        }
    }

    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    pub fn sign_tls_binding(
        &self,
        role: HandshakeRole,
        tls_cert_blake3: &[u8; 32],
        tls_exporter: &[u8; 32],
    ) -> Vec<u8> {
        let msg = build_tls_binding_message(role, tls_cert_blake3, tls_exporter);
        self.signing_key.sign(&msg).to_bytes().to_vec()
    }

    pub fn sign_discovery_beacon(
        &self,
        protocol_version: u16,
        nickname: &str,
        quic_port: u16,
        status: u8,
        nonce: u64,
        timestamp_unix_s: u64,
    ) -> Vec<u8> {
        let msg = build_discovery_beacon_message(
            protocol_version,
            &self.peer_id,
            &self.public_key_bytes(),
            nickname,
            quic_port,
            status,
            nonce,
            timestamp_unix_s,
        );
        self.signing_key.sign(&msg).to_bytes().to_vec()
    }
}

fn load_key_from_path<Fp, Fu>(key_path: &Path, protect: &Fp, unprotect: &Fu) -> Result<SigningKey>
where
    Fp: Fn(&[u8]) -> Result<Vec<u8>>,
    Fu: Fn(&[u8]) -> Result<Vec<u8>>,
{
    let bytes = fs::read(key_path).with_context(|| format!("No se pudo leer {:?}", key_path))?;
    if let Some(blob) = bytes.strip_prefix(DPAPI_KEY_MAGIC) {
        let mut plain =
            unprotect(blob).with_context(|| format!("No se pudo descifrar {:?}", key_path))?;
        if plain.len() != 32 {
            plain.fill(0);
            return Err(anyhow!(
                "Archivo de identidad protegido corrupto {:?} (longitud descifrada {})",
                key_path,
                plain.len()
            ));
        }
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&plain);
        plain.fill(0);
        let key = SigningKey::from_bytes(&seed);
        seed.fill(0);
        Ok(key)
    } else if bytes.len() == 32 {
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&bytes);
        let key = SigningKey::from_bytes(&seed);
        if key_path.extension().and_then(|e| e.to_str()) != Some("bak")
            && let Err(err) = write_protected_identity_file(key_path, &seed, protect)
        {
            warn!(
                error = %err,
                path = %key_path.display(),
                "No se pudo migrar identity.key a DPAPI; se mantiene sin cifrar"
            );
        }
        seed.fill(0);
        Ok(key)
    } else {
        Err(anyhow!(
            "Archivo de identidad corrupto {:?} (longitud {})",
            key_path,
            bytes.len()
        ))
    }
}

fn write_atomic_bytes(path: &Path, data: &[u8]) -> Result<()> {
    write_atomic_bytes_with_backup(path, data, true)
}

fn write_atomic_bytes_with_backup(path: &Path, data: &[u8], update_backup: bool) -> Result<()> {
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp_os);

    {
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)
            .with_context(|| format!("No se pudo escribir {:?}", tmp))?;
        f.write_all(data)
            .with_context(|| format!("No se pudo volcar {:?}", tmp))?;
        f.sync_all()
            .with_context(|| format!("No se pudo sincronizar {:?}", tmp))?;
    }

    if path.exists() {
        if update_backup {
            let mut bak_os = path.as_os_str().to_os_string();
            bak_os.push(".bak");
            let backup = std::path::PathBuf::from(bak_os);
            replace_file_with_backup(&tmp, path, &backup)?;
        } else {
            // Al recuperar desde `.bak`, reemplazamos usando un respaldo temporal
            // para no sobrescribir nunca el `.bak` válido con el archivo corrupto.
            let mut old_os = path.as_os_str().to_os_string();
            old_os.push(".laneco.old");
            let old_tmp = std::path::PathBuf::from(old_os);
            replace_file_with_backup(&tmp, path, &old_tmp)?;
            let _ = fs::remove_file(&old_tmp);
        }
    } else {
        fs::rename(&tmp, path).with_context(|| format!("No se pudo guardar {:?}", path))?;
    }
    Ok(())
}

fn write_protected_identity_file<Fp>(path: &Path, seed: &[u8; 32], protect: &Fp) -> Result<()>
where
    Fp: Fn(&[u8]) -> Result<Vec<u8>>,
{
    write_protected_identity_file_with_backup(path, seed, protect, true)
}

fn write_protected_identity_file_with_backup<Fp>(
    path: &Path,
    seed: &[u8; 32],
    protect: &Fp,
    update_backup: bool,
) -> Result<()>
where
    Fp: Fn(&[u8]) -> Result<Vec<u8>>,
{
    let blob = protect(seed)?;
    let mut encoded = Vec::with_capacity(DPAPI_KEY_MAGIC.len() + blob.len());
    encoded.extend_from_slice(DPAPI_KEY_MAGIC);
    encoded.extend_from_slice(&blob);
    write_atomic_bytes_with_backup(path, &encoded, update_backup)
}

fn build_tls_binding_message(
    role: HandshakeRole,
    tls_cert_blake3: &[u8; 32],
    tls_exporter: &[u8; 32],
) -> Vec<u8> {
    let role_tag = role.domain_bytes();
    let mut msg = Vec::with_capacity(HANDSHAKE_DOMAIN_TAG.len() + role_tag.len() + 64);
    msg.extend_from_slice(HANDSHAKE_DOMAIN_TAG);
    msg.extend_from_slice(role_tag);
    msg.extend_from_slice(tls_cert_blake3);
    msg.extend_from_slice(tls_exporter);
    msg
}

pub fn verify_tls_binding(
    claimed_peer_id: PeerId,
    ed25519_pubkey: &[u8; 32],
    expected_role: HandshakeRole,
    actual_tls_cert_blake3: &[u8; 32],
    expected_tls_exporter: &[u8; 32],
    signature_bytes: &[u8],
) -> Result<()> {
    let derived = PeerId::from_pubkey(ed25519_pubkey);
    if derived != claimed_peer_id {
        return Err(anyhow!(
            "PeerId inconsistente con la clave pública Ed25519 presentada"
        ));
    }

    let verifying_key = VerifyingKey::from_bytes(ed25519_pubkey)
        .map_err(|_| anyhow!("Clave pública Ed25519 inválida"))?;
    let sig_arr: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| anyhow!("Longitud de firma Ed25519 inválida"))?;
    let signature = Signature::from_bytes(&sig_arr);

    let msg =
        build_tls_binding_message(expected_role, actual_tls_cert_blake3, expected_tls_exporter);
    verifying_key
        .verify_strict(&msg, &signature)
        .map_err(|_| anyhow!("Firma Ed25519 del handshake inválida para esta sesión TLS"))
}

#[allow(clippy::too_many_arguments)]
fn build_discovery_beacon_message(
    protocol_version: u16,
    peer_id: &PeerId,
    ed25519_pubkey: &[u8; 32],
    nickname: &str,
    quic_port: u16,
    status: u8,
    nonce: u64,
    timestamp_unix_s: u64,
) -> Vec<u8> {
    let nick_bytes = nickname.as_bytes();
    let mut msg = Vec::with_capacity(
        DISCOVERY_BEACON_DOMAIN_TAG.len() + 2 + 32 + 32 + 4 + nick_bytes.len() + 2 + 1 + 8 + 8,
    );
    msg.extend_from_slice(DISCOVERY_BEACON_DOMAIN_TAG);
    msg.extend_from_slice(&protocol_version.to_be_bytes());
    msg.extend_from_slice(&peer_id.0);
    msg.extend_from_slice(ed25519_pubkey);
    msg.extend_from_slice(&(nick_bytes.len() as u32).to_be_bytes());
    msg.extend_from_slice(nick_bytes);
    msg.extend_from_slice(&quic_port.to_be_bytes());
    msg.push(status);
    msg.extend_from_slice(&nonce.to_be_bytes());
    msg.extend_from_slice(&timestamp_unix_s.to_be_bytes());
    msg
}

#[allow(clippy::too_many_arguments)]
pub fn verify_discovery_beacon_signature(
    protocol_version: u16,
    claimed_peer_id: PeerId,
    ed25519_pubkey: &[u8; 32],
    nickname: &str,
    quic_port: u16,
    status: u8,
    nonce: u64,
    timestamp_unix_s: u64,
    signature_bytes: &[u8],
) -> Result<()> {
    let derived = PeerId::from_pubkey(ed25519_pubkey);
    if derived != claimed_peer_id {
        return Err(anyhow!(
            "PeerId inconsistente con la clave pública Ed25519 del anuncio"
        ));
    }
    let verifying_key = VerifyingKey::from_bytes(ed25519_pubkey)
        .map_err(|_| anyhow!("Clave pública Ed25519 inválida en anuncio"))?;
    let sig_arr: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| anyhow!("Longitud de firma Ed25519 inválida en anuncio"))?;
    let signature = Signature::from_bytes(&sig_arr);
    let msg = build_discovery_beacon_message(
        protocol_version,
        &claimed_peer_id,
        ed25519_pubkey,
        nickname,
        quic_port,
        status,
        nonce,
        timestamp_unix_s,
    );
    verifying_key
        .verify_strict(&msg, &signature)
        .map_err(|_| anyhow!("Firma Ed25519 del anuncio de descubrimiento inválida"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TofuDecision {
    FirstUseUnpinned,
    VerifiedPinned,
    PinnedKeyMismatch,
    Blocked,
}

impl TofuDecision {
    pub fn label(self) -> &'static str {
        match self {
            Self::FirstUseUnpinned => "Primer contacto",
            Self::VerifiedPinned => "De confianza",
            Self::PinnedKeyMismatch => "ALERTA: Clave modificada",
            Self::Blocked => "Bloqueado",
        }
    }
}

pub fn evaluate_peer_trust(
    privacy: &PrivacyConfig,
    peer_id: PeerId,
    pubkey: &[u8; 32],
) -> TofuDecision {
    let peer_hex = peer_id.to_string();
    if privacy.blocked_peer_ids.iter().any(|b| b == &peer_hex) {
        return TofuDecision::Blocked;
    }

    let pubkey_hex = bytes_to_hex(pubkey);
    if let Some(entry) = privacy.trusted_peers.iter().find(|t| t.peer_id == peer_hex) {
        if entry.public_key_hex.eq_ignore_ascii_case(&pubkey_hex) {
            TofuDecision::VerifiedPinned
        } else {
            TofuDecision::PinnedKeyMismatch
        }
    } else {
        TofuDecision::FirstUseUnpinned
    }
}

/// Devuelve `true` únicamente cuando la clave Ed25519 verificada coincide con la fijada localmente.
pub fn is_peer_trust_strictly_verified(decision: TofuDecision) -> bool {
    matches!(decision, TofuDecision::VerifiedPinned)
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug)]
struct P2pServerCertVerifier {
    provider: Arc<CryptoProvider>,
}

impl P2pServerCertVerifier {
    fn new(provider: Arc<CryptoProvider>) -> Arc<Self> {
        Arc::new(Self { provider })
    }
}

impl ServerCertVerifier for P2pServerCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if end_entity.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::BadEncoding,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[derive(Debug)]
struct P2pClientCertVerifier {
    provider: Arc<CryptoProvider>,
}

impl P2pClientCertVerifier {
    fn new(provider: Arc<CryptoProvider>) -> Arc<Self> {
        Arc::new(Self { provider })
    }
}

impl ClientCertVerifier for P2pClientCertVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        if end_entity.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::BadEncoding,
            ));
        }
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub fn build_quic_configs(
    identity: &NodeIdentity,
    heartbeat_secs: u64,
    idle_timeout_secs: u64,
) -> Result<(quinn::ServerConfig, quinn::ClientConfig, [u8; 32])> {
    let pkcs8 = identity
        .signing_key
        .to_pkcs8_der()
        .context("Error exportando clave Ed25519 a PKCS#8 DER")?;
    let pkcs8_der = PrivatePkcs8KeyDer::from(pkcs8.as_bytes().to_vec());
    let rcgen_key = KeyPair::from_pkcs8_der_and_sign_algo(&pkcs8_der, &PKCS_ED25519)
        .context("Error creando KeyPair rcgen desde Ed25519")?;

    let san = format!("laneco-{}.local", identity.peer_id().short_hex());
    let params = CertificateParams::new(vec![san, "localhost".to_string()])
        .context("Error creando CertificateParams")?;
    let cert = params
        .self_signed(&rcgen_key)
        .context("Error generando certificado X.509 autofirmado")?;

    let cert_der: CertificateDer<'static> = cert.der().clone();
    let cert_blake3: [u8; 32] = *blake3::hash(cert_der.as_ref()).as_bytes();

    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());

    let mut server_tls = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .context("Error configurando TLS 1.3 en servidor")?
        .with_client_cert_verifier(P2pClientCertVerifier::new(provider.clone()))
        .with_single_cert(
            vec![cert_der.clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8.as_bytes().to_vec())),
        )
        .context("Error asignando certificado QUIC al servidor")?;
    server_tls.alpn_protocols = vec![ALPN_LANECO.to_vec()];

    let quic_server_crypto =
        QuicServerConfig::try_from(server_tls).context("Error convirtiendo ServerConfig a QUIC")?;
    let mut server_config = quinn::ServerConfig::with_crypto(Arc::new(quic_server_crypto));

    let mut client_tls = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .context("Error configurando TLS 1.3 en cliente")?
        .dangerous()
        .with_custom_certificate_verifier(P2pServerCertVerifier::new(provider))
        .with_client_auth_cert(vec![cert_der], PrivateKeyDer::Pkcs8(pkcs8_der))
        .context("Error asignando certificado mTLS al cliente")?;
    client_tls.alpn_protocols = vec![ALPN_LANECO.to_vec()];

    let quic_client_crypto =
        QuicClientConfig::try_from(client_tls).context("Error convirtiendo ClientConfig a QUIC")?;
    let mut client_config = quinn::ClientConfig::new(Arc::new(quic_client_crypto));

    let mut transport = quinn::TransportConfig::default();
    // Keep-alive periódico para mantener mapeos NAT/firewall y detectar caídas rápidas en LAN.
    let keep_alive = Duration::from_secs(heartbeat_secs.max(2));
    // Idle timeout al menos 2x heartbeat + margen para tolerar pausas cortas de Wi-Fi/ahorro CPU.
    let idle = Duration::from_secs(idle_timeout_secs.max(heartbeat_secs * 2 + 2));
    transport.keep_alive_interval(Some(keep_alive));
    let idle_timeout = quinn::IdleTimeout::try_from(idle)
        .map_err(|_| anyhow!("Timeout de inactividad fuera de rango"))?;
    transport.max_idle_timeout(Some(idle_timeout));
    // BBR prioriza ancho de banda medido y colas cortas frente a Cubic, evitando caídas bruscas
    // ante pequeño jitter o pérdida puntual en LAN/Wi-Fi durante vídeo a 60 fps.
    transport.congestion_controller_factory(Arc::new(quinn::congestion::BbrConfig::default()));
    // RTT inicial de 15 ms (vs 333 ms RFC 9002) para arranque y recuperación rápidos en LAN.
    transport.initial_rtt(Duration::from_millis(15));
    // 256 streams uni concurrentes cubren vídeo, control y transferencias paralelas sin bloqueo.
    let _ = transport.max_concurrent_uni_streams(256u32.into());
    // Ventana de stream de 1 MiB: absorbe ráfagas IDR (150–400 KB) sin acumular muchos frames
    // viejos; en LAN (RTT ~2 ms) sigue permitiendo >400 MB/s por transferencia.
    transport.stream_receive_window((1024u32 * 1024).into());
    // Ventanas agregadas de conexión de 8 MiB para coexistencia fluida de vídeo, chat y archivos.
    transport.receive_window((8u32 * 1024 * 1024).into());
    transport.send_window(8 * 1024 * 1024);
    let transport_arc = Arc::new(transport);

    server_config.transport_config(transport_arc.clone());
    client_config.transport_config(transport_arc);

    Ok((server_config, client_config, cert_blake3))
}

pub fn derive_channel_salt(channel: &str) -> [u8; 16] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"LANECO_CHANNEL_SALT_V2:");
    hasher.update(channel.trim().to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&digest.as_bytes()[..16]);
    salt
}

pub fn derive_channel_key(password: &str, salt: &[u8; 16]) -> Result<[u8; 32]> {
    #[cfg(test)]
    CHANNEL_KDF_CALLS.with(|calls| calls.set(calls.get() + 1));

    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow!("Error derivando clave de canal con Argon2id: {e}"))?;
    Ok(key)
}

pub fn derive_channel_key_for_channel(channel: &str, password: &str) -> Result<[u8; 32]> {
    let salt = derive_channel_salt(channel);
    derive_channel_key(password, &salt)
}

fn build_channel_aad(channel: &str, sender_peer_id: &PeerId, msg_id: u64) -> Vec<u8> {
    let ch_bytes = channel.as_bytes();
    let mut aad = Vec::with_capacity(16 + 4 + ch_bytes.len() + 32 + 8);
    aad.extend_from_slice(b"LANECO_CH_AAD_V2");
    aad.extend_from_slice(&(ch_bytes.len() as u32).to_be_bytes());
    aad.extend_from_slice(ch_bytes);
    aad.extend_from_slice(&sender_peer_id.0);
    aad.extend_from_slice(&msg_id.to_be_bytes());
    aad
}

pub fn encrypt_channel_message_with_key(
    key: &[u8; 32],
    channel: &str,
    sender_peer_id: &PeerId,
    msg_id: u64,
    plaintext: &str,
) -> Result<ChannelBody> {
    let mut nonce_bytes = [0u8; 12];
    UnwrapErr(SysRng).fill_bytes(&mut nonce_bytes);

    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = Nonce::from(nonce_bytes);
    let aad = build_channel_aad(channel, sender_peer_id, msg_id);

    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext.as_bytes(),
                aad: &aad,
            },
        )
        .map_err(|_| anyhow!("Error cifrando mensaje de canal"))?;

    Ok(ChannelBody::Encrypted {
        nonce: nonce_bytes,
        ciphertext,
    })
}

pub fn decrypt_channel_message_with_key(
    key: &[u8; 32],
    channel: &str,
    sender_peer_id: &PeerId,
    msg_id: u64,
    body: &ChannelBody,
) -> Result<String> {
    match body {
        ChannelBody::PlainText(_) => Err(anyhow!(
            "Downgrade a texto plano rechazado en canal cifrado"
        )),
        ChannelBody::Encrypted { nonce, ciphertext } => {
            let cipher = ChaCha20Poly1305::new(key.into());
            let aad = build_channel_aad(channel, sender_peer_id, msg_id);
            let plaintext = cipher
                .decrypt(
                    nonce.into(),
                    Payload {
                        msg: ciphertext.as_slice(),
                        aad: &aad,
                    },
                )
                .map_err(|_| anyhow!("Contraseña incorrecta, AAD inválido o mensaje corrupto"))?;
            String::from_utf8(plaintext).context("El mensaje descifrado no es UTF-8 válido")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_sign_and_verify_tls_binding() {
        let id = NodeIdentity::generate_ephemeral();
        let fake_cert_hash = [0xAB; 32];
        let fake_exporter = [0x55; 32];
        let sig = id.sign_tls_binding(HandshakeRole::Client, &fake_cert_hash, &fake_exporter);

        verify_tls_binding(
            id.peer_id(),
            &id.public_key_bytes(),
            HandshakeRole::Client,
            &fake_cert_hash,
            &fake_exporter,
            &sig,
        )
        .expect("firma válida debe verificarse");

        assert!(
            verify_tls_binding(
                id.peer_id(),
                &id.public_key_bytes(),
                HandshakeRole::Server,
                &fake_cert_hash,
                &fake_exporter,
                &sig,
            )
            .is_err(),
            "la firma de rol cliente no debe servir como servidor (reflexión)"
        );

        let wrong_hash = [0xCD; 32];
        assert!(
            verify_tls_binding(
                id.peer_id(),
                &id.public_key_bytes(),
                HandshakeRole::Client,
                &wrong_hash,
                &fake_exporter,
                &sig,
            )
            .is_err()
        );

        let other_exporter = [0x66; 32];
        assert!(
            verify_tls_binding(
                id.peer_id(),
                &id.public_key_bytes(),
                HandshakeRole::Client,
                &fake_cert_hash,
                &other_exporter,
                &sig,
            )
            .is_err(),
            "el replay hacia otro exportador TLS debe fallar"
        );
    }

    #[test]
    fn builds_quic_configs_from_ed25519_identity() {
        let id = NodeIdentity::generate_ephemeral();
        let (_srv, _cli, hash) = build_quic_configs(&id, 5, 18).expect("configs QUIC válidas");
        assert_ne!(hash, [0u8; 32]);
    }

    #[test]
    fn channel_encryption_cached_key_aad_and_downgrade_rejection() {
        let sender = PeerId::from_pubkey(&[1u8; 32]);
        let other_sender = PeerId::from_pubkey(&[2u8; 32]);

        let before = CHANNEL_KDF_CALLS.with(std::cell::Cell::get);
        let key = derive_channel_key_for_channel("#Privado", "secreto123").expect("derivación");
        let after_join = CHANNEL_KDF_CALLS.with(std::cell::Cell::get);
        assert_eq!(after_join, before + 1);

        for idx in 1..=5u64 {
            let body =
                encrypt_channel_message_with_key(&key, "#Privado", &sender, idx, "Hola seguro")
                    .expect("cifrado");
            let plain = decrypt_channel_message_with_key(&key, "#Privado", &sender, idx, &body)
                .expect("descifrado");
            assert_eq!(plain, "Hola seguro");

            // AAD inválido: otro canal, otro emisor u otro msg_id debe fallar
            assert!(decrypt_channel_message_with_key(&key, "#Otro", &sender, idx, &body).is_err());
            assert!(
                decrypt_channel_message_with_key(&key, "#Privado", &other_sender, idx, &body)
                    .is_err()
            );
            assert!(
                decrypt_channel_message_with_key(&key, "#Privado", &sender, idx + 1, &body)
                    .is_err()
            );
        }
        // Enviar/recibir 5 mensajes reutiliza clave cacheada sin volver a ejecutar Argon2
        assert_eq!(CHANNEL_KDF_CALLS.with(std::cell::Cell::get), after_join);

        let wrong_key = derive_channel_key_for_channel("#Privado", "otra_clave").expect("kdf");
        let body =
            encrypt_channel_message_with_key(&key, "#Privado", &sender, 42, "Secreto").unwrap();
        assert!(
            decrypt_channel_message_with_key(&wrong_key, "#Privado", &sender, 42, &body).is_err()
        );

        // Rechaza downgrade a texto plano
        assert!(
            decrypt_channel_message_with_key(
                &key,
                "#Privado",
                &sender,
                43,
                &ChannelBody::PlainText("ataque".to_string()),
            )
            .is_err()
        );
    }

    #[test]
    fn legacy_identity_migrates_to_protected_format_and_preserves_peer_id() {
        let dir = std::env::temp_dir().join(format!("laneco_id_mig_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("crear dir temp");

        let legacy = SigningKey::generate(&mut UnwrapErr(SysRng));
        let expected_peer = PeerId::from_pubkey(&legacy.verifying_key().to_bytes());
        let key_path = dir.join("identity.key");
        fs::write(&key_path, legacy.to_bytes()).expect("escribir formato legacy 32B");

        let fake_protect =
            |raw: &[u8]| -> Result<Vec<u8>> { Ok(raw.iter().map(|b| b ^ 0xA5).collect()) };
        let fake_unprotect =
            |blob: &[u8]| -> Result<Vec<u8>> { Ok(blob.iter().map(|b| b ^ 0xA5).collect()) };

        let migrated =
            NodeIdentity::load_or_generate_with_dpapi(&dir, fake_protect, fake_unprotect)
                .expect("migración válida");
        assert_eq!(migrated.peer_id(), expected_peer);

        let disk = fs::read(&key_path).expect("leer clave migrada");
        assert!(disk.starts_with(DPAPI_KEY_MAGIC));

        let reloaded =
            NodeIdentity::load_or_generate_with_dpapi(&dir, fake_protect, fake_unprotect)
                .expect("recarga protegida");
        assert_eq!(reloaded.peer_id(), expected_peer);

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn windows_dpapi_identity_roundtrip_and_migration() {
        let dir = std::env::temp_dir().join(format!("laneco_dpapi_win_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("crear dir");

        let legacy = SigningKey::generate(&mut UnwrapErr(SysRng));
        let expected = PeerId::from_pubkey(&legacy.verifying_key().to_bytes());
        fs::write(dir.join("identity.key"), legacy.to_bytes()).expect("escribir legacy");

        let first = NodeIdentity::load_or_generate(&dir).expect("migrar con DPAPI");
        assert_eq!(first.peer_id(), expected);
        let raw_on_disk = fs::read(dir.join("identity.key")).expect("leer");
        assert!(raw_on_disk.starts_with(DPAPI_KEY_MAGIC));

        let second = NodeIdentity::load_or_generate(&dir).expect("leer DPAPI");
        assert_eq!(second.peer_id(), expected);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovers_identity_from_backup_when_primary_missing_or_corrupt() {
        let dir = std::env::temp_dir().join(format!("laneco_id_bak_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("crear dir");

        let fake_protect =
            |raw: &[u8]| -> Result<Vec<u8>> { Ok(raw.iter().map(|b| b ^ 0x5A).collect()) };
        let fake_unprotect =
            |blob: &[u8]| -> Result<Vec<u8>> { Ok(blob.iter().map(|b| b ^ 0x5A).collect()) };

        let legacy = SigningKey::generate(&mut UnwrapErr(SysRng));
        let expected_peer = PeerId::from_pubkey(&legacy.verifying_key().to_bytes());
        let key_path = dir.join("identity.key");
        fs::write(&key_path, legacy.to_bytes()).expect("escribir legacy");

        // Migración genera identity.key protegido y preserva backup .bak.
        let migrated =
            NodeIdentity::load_or_generate_with_dpapi(&dir, fake_protect, fake_unprotect)
                .expect("migrar");
        assert_eq!(migrated.peer_id(), expected_peer);
        assert!(dir.join("identity.key.bak").exists());

        // Si el primario se corrompe, se recupera automáticamente desde .bak sin corromper .bak.
        fs::write(&key_path, b"corrupt").expect("corromper primario");
        let recovered =
            NodeIdentity::load_or_generate_with_dpapi(&dir, fake_protect, fake_unprotect)
                .expect("recuperar desde backup");
        assert_eq!(recovered.peer_id(), expected_peer);
        assert_eq!(
            fs::read(dir.join("identity.key.bak")).expect("leer backup intacto"),
            legacy.to_bytes(),
            "la recuperación no debe sobrescribir identity.key.bak con bytes corruptos"
        );

        // Si el primario desaparece, también se restaura desde .bak.
        fs::remove_file(&key_path).expect("borrar primario");
        let restored =
            NodeIdentity::load_or_generate_with_dpapi(&dir, fake_protect, fake_unprotect)
                .expect("restaurar primario");
        assert_eq!(restored.peer_id(), expected_peer);
        assert!(key_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
