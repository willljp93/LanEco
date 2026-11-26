use crate::core::config::PrivacyConfig;
use crate::core::protocol::{ChannelBody, PeerId};
use anyhow::{Context, Result, anyhow};
use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use ed25519_dalek::pkcs8::EncodePrivateKey;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rand::RngCore;
use rand::rngs::OsRng;
use rcgen::{CertificateParams, KeyPair, PKCS_ED25519};
use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const HANDSHAKE_DOMAIN_TAG: &[u8] = b"LANECO_V1_TLS_BIND:";
const ALPN_LANECO: &[u8] = b"laneco/1";

#[derive(Clone)]
pub struct NodeIdentity {
    signing_key: SigningKey,
    peer_id: PeerId,
}

impl NodeIdentity {
    /// Carga `identity.key` (32 bytes Ed25519) desde el perfil o genera uno nuevo.
    pub fn load_or_generate(profile_dir: &Path) -> Result<Self> {
        let key_path = profile_dir.join("identity.key");
        let signing_key = if key_path.exists() {
            let bytes = fs::read(&key_path)
                .with_context(|| format!("No se pudo leer {:?}", key_path))?;
            if bytes.len() != 32 {
                return Err(anyhow!(
                    "Archivo de identidad corrupto {:?} (longitud {}, esperada 32)",
                    key_path,
                    bytes.len()
                ));
            }
            let mut seed = [0u8; 32];
            seed.copy_from_slice(&bytes);
            SigningKey::from_bytes(&seed)
        } else {
            let mut csprng = OsRng;
            let key = SigningKey::generate(&mut csprng);
            let tmp = key_path.with_extension("key.tmp");
            fs::write(&tmp, key.to_bytes())
                .with_context(|| format!("No se pudo escribir {:?}", tmp))?;
            fs::rename(&tmp, &key_path)
                .with_context(|| format!("No se pudo guardar {:?}", key_path))?;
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
        let mut csprng = OsRng;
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

    pub fn sign_tls_binding(&self, tls_cert_blake3: &[u8; 32]) -> Vec<u8> {
        let mut msg = Vec::with_capacity(HANDSHAKE_DOMAIN_TAG.len() + 32);
        msg.extend_from_slice(HANDSHAKE_DOMAIN_TAG);
        msg.extend_from_slice(tls_cert_blake3);
        self.signing_key.sign(&msg).to_bytes().to_vec()
    }
}

pub fn verify_tls_binding(
    claimed_peer_id: PeerId,
    ed25519_pubkey: &[u8; 32],
    tls_cert_blake3: &[u8; 32],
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

    let mut msg = Vec::with_capacity(HANDSHAKE_DOMAIN_TAG.len() + 32);
    msg.extend_from_slice(HANDSHAKE_DOMAIN_TAG);
    msg.extend_from_slice(tls_cert_blake3);

    verifying_key
        .verify_strict(&msg, &signature)
        .map_err(|_| anyhow!("Firma Ed25519 del handshake inválida"))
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
            Self::FirstUseUnpinned => "TOFU (Nuevo)",
            Self::VerifiedPinned => "Verificado",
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
    if let Some(entry) = privacy
        .trusted_peers
        .iter()
        .find(|t| t.peer_id == peer_hex)
    {
        if entry.public_key_hex.eq_ignore_ascii_case(&pubkey_hex) {
            TofuDecision::VerifiedPinned
        } else {
            TofuDecision::PinnedKeyMismatch
        }
    } else {
        TofuDecision::FirstUseUnpinned
    }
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

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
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

    let provider = Arc::new(rustls::crypto::ring::default_provider());

    let mut server_tls = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .context("Error configurando TLS 1.3 en servidor")?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], PrivateKeyDer::Pkcs8(pkcs8_der))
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
        .with_no_client_auth();
    client_tls.alpn_protocols = vec![ALPN_LANECO.to_vec()];

    let quic_client_crypto =
        QuicClientConfig::try_from(client_tls).context("Error convirtiendo ClientConfig a QUIC")?;
    let mut client_config = quinn::ClientConfig::new(Arc::new(quic_client_crypto));

    let mut transport = quinn::TransportConfig::default();
    let keep_alive = Duration::from_secs(heartbeat_secs.max(2));
    let idle = Duration::from_secs(idle_timeout_secs.max(heartbeat_secs * 2 + 2));
    transport.keep_alive_interval(Some(keep_alive));
    let idle_timeout = quinn::IdleTimeout::try_from(idle)
        .map_err(|_| anyhow!("Timeout de inactividad fuera de rango"))?;
    transport.max_idle_timeout(Some(idle_timeout));
    let transport_arc = Arc::new(transport);

    server_config.transport_config(transport_arc.clone());
    client_config.transport_config(transport_arc);

    Ok((server_config, client_config, cert_blake3))
}

pub fn derive_channel_key(password: &str, salt: &[u8; 16]) -> Result<[u8; 32]> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow!("Error derivando clave de canal con Argon2id: {e}"))?;
    Ok(key)
}

pub fn encrypt_channel_message(password: &str, plaintext: &str) -> Result<ChannelBody> {
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce_bytes);

    let key = derive_channel_key(password, &salt)?;
    let cipher = ChaCha20Poly1305::new((&key).into());
    let nonce = Nonce::from_slice(&nonce_bytes);

    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| anyhow!("Error cifrando mensaje de canal"))?;

    Ok(ChannelBody::Encrypted {
        salt,
        nonce: nonce_bytes,
        ciphertext,
    })
}

pub fn decrypt_channel_message(password: &str, body: &ChannelBody) -> Result<String> {
    match body {
        ChannelBody::PlainText(text) => Ok(text.clone()),
        ChannelBody::Encrypted {
            salt,
            nonce,
            ciphertext,
        } => {
            let key = derive_channel_key(password, salt)?;
            let cipher = ChaCha20Poly1305::new((&key).into());
            let plaintext = cipher
                .decrypt(Nonce::from_slice(nonce), ciphertext.as_slice())
                .map_err(|_| anyhow!("Contraseña incorrecta o mensaje de canal corrupto"))?;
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
        let sig = id.sign_tls_binding(&fake_cert_hash);

        verify_tls_binding(
            id.peer_id(),
            &id.public_key_bytes(),
            &fake_cert_hash,
            &sig,
        )
        .expect("firma válida debe verificarse");

        let wrong_hash = [0xCD; 32];
        assert!(
            verify_tls_binding(id.peer_id(), &id.public_key_bytes(), &wrong_hash, &sig).is_err()
        );
    }

    #[test]
    fn builds_quic_configs_from_ed25519_identity() {
        let id = NodeIdentity::generate_ephemeral();
        let (_srv, _cli, hash) = build_quic_configs(&id, 5, 18).expect("configs QUIC válidas");
        assert_ne!(hash, [0u8; 32]);
    }

    #[test]
    fn channel_encryption_roundtrip_and_wrong_password() {
        let body = encrypt_channel_message("secreto123", "Mensaje privado del canal")
            .expect("cifrado válido");
        let decrypted =
            decrypt_channel_message("secreto123", &body).expect("descifrado con clave correcta");
        assert_eq!(decrypted, "Mensaje privado del canal");

        assert!(decrypt_channel_message("clave_erronea", &body).is_err());
    }
}
