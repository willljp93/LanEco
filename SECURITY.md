# Política de seguridad

## Versiones soportadas

| Versión | Soporte de seguridad |
| --- | --- |
| `0.2.x` (`0.2.4+`, `PROTOCOL_VERSION = 2`) | Soportada (`0.2.1`–`0.2.3` mantienen compatibilidad v2; se recomienda `0.2.4+`) |
| `0.1.x` | Reemplazada por `0.2.1+` (sin parches ni compatibilidad de red v2) |
| `< 0.1.0` / nodos `PROTOCOL_VERSION = 1` | No soportada |

## Modelo de seguridad de LanEco

LanEco está diseñado para comunicaciones directas P2P en red local o VLAN privada sin servidor central:

- **Identidad por nodo y almacenamiento en reposo:**
  - Cada perfil genera un par de claves **Ed25519**. El identificador completo `PeerId` es el hash **BLAKE3** de 32 bytes de la clave pública Ed25519.
  - En Windows, la semilla privada de `identity.key` se cifra en reposo mediante **DPAPI** (`CryptProtectData`, ámbito `CurrentUser`, entropía de dominio `LanEco.Identity.v2`), se escribe de forma atómica conservando respaldo `identity.key.bak` (con recuperación automática si el archivo principal falta o se corrompe) y el directorio de perfil aplica de forma *best-effort* ACL NTFS restrictiva al usuario actual mediante `icacls`. Las claves heredadas de 32 bytes sin proteger se migran automáticamente a DPAPI al arrancar.
- **Transporte mTLS y vinculación criptográfica de sesión (`PROTOCOL_VERSION = 2`, ALPN `laneco/2`):**
  - Todas las conexiones entre pares usan **QUIC** sobre **TLS 1.3** (`rustls` + `ring`) con **autenticación mutua (mTLS)** obligatoria: tanto el servidor (`P2pClientCertVerifier`) como el cliente (`P2pServerCertVerifier`) exigen y validan el certificado X.509 autofirmado presentado por el par.
  - Durante el handshake (`HandshakeHello` / `HandshakeAck`), ambos extremos extraen 32 bytes de material de sesión TLS 1.3 mediante `export_keying_material` (`EXPORTER-laneco-handshake-v2`) y firman con su clave privada **Ed25519** la tupla `(rol CLIENT:/SERVER:, peer_id, blake3(certificado_hoja_real), tls_exporter)`.
  - Cada extremo verifica la firma contra el **hash BLAKE3 del certificado real observado en `conn.peer_identity()`** y el exporter TLS de esa misma conexión, rechazando firmas repetidas de handshakes anteriores, ataques de reflexión cliente/servidor o suplantaciones MITM.
  - **Límite de TOFU (*Trust On First Use*):** Los contactos verificados fijan su identidad criptográfica para advertir y bloquear cambios inesperados de huella. No obstante, en el primer contacto antes de verificar la huella fuera de banda, TOFU asume ausencia de MITM activo previo al fijado; los pares sensibles deben verificarse comparando su huella Ed25519.
- **Canales privados por contraseña y enrutamiento por membresía:**
  - Los nodos anuncian su membresía de canales (`ChannelMembershipSync` / `ChannelMembershipUpdate`) y los envíos de canal se enrutan únicamente a pares miembros conocidos por el emisor.
  - **Limitación del modelo P2P sin directorio:** En una malla P2P sin servidor autoritativo, la membresía depende de los anuncios de los pares conectados; un par malicioso podría anunciar unión a un canal sin contraseña para recibir tráfico de ese canal.
  - **Canales con contraseña:** La clave de 256 bits se deriva una única vez al ejecutar `/join` mediante **Argon2id** con salt determinístico derivado del nombre normalizado del canal (`LANECO_CHANNEL_SALT_V2:`) y se almacena en memoria en el estado de sesión. Cada mensaje cifra su carga con **ChaCha20-Poly1305** usando nonce aleatorio de 96 bits y **AAD** ligado a `(canal, sender_peer_id, msg_id)`. El receptor limita el descifrado por par a 40 operaciones/segundo para mitigar inundaciones.
  - **Protección contra degradación silenciosa y metadatos sin cifrar:** Si un canal local tiene contraseña, cualquier trama `ChannelBody::PlainText` entrante para ese canal se rechaza y emite un aviso explícito de seguridad en la UI; del mismo modo, los mensajes `ChannelBody::Encrypted` en un canal local sin contraseña no se muestran en claro ni se aceptan silenciosamente, notificando al usuario. Además, acciones de metadatos y adjuntos que en `v2` todavía no disponen de envoltorio cifrado (`EditMessage`, `DeleteMessage`, `PinMessage`, `ChannelTopic`, `ReactionToggle`, `PollCreate`, `VotePoll`, `Nudge`, `TypingIndicator`, `FileOffer`) se bloquean tanto al enviar como al recibir dentro de canales con contraseña emitiendo un aviso explícito hasta su cifrado en protocolo `v3`. La detección de `#Main` es insensible a mayúsculas.
  - **Canales sin contraseña (`#Main` y públicos):** Viajan protegidos por el cifrado de transporte QUIC/TLS 1.3 punto a punto hacia cada miembro conectado, sin capa criptográfica adicional por canal.
- **Anti-replay e identidad compuesta de mensajes:**
  - Los identificadores de mensaje en red (`msg_id`) se generan con CSPRNG de 63 bits no nulos (`OsRng`).
  - Cada sesión mantiene una ventana deslizante anti-replay (`PeerReplayWindow`, últimos 4096 IDs por par) independiente de diferencias de reloj local entre equipos.
  - La unicidad persistente (ediciones, fijados, borrados, reacciones y deduplicación de entrega) usa la clave compuesta `(sender_peer_full, wire_msg_id)`.
- **Consentimiento estricto y protección contra DoS de entrada:**
  - Los beacons UDP y mDNS deben pasar validación estricta (`protocol_version == 2`, `peer_id == BLAKE3(ed25519_pubkey)`, `quic_port >= 1024`, IP origen válida no inespecífica ni multicast).
  - La reconexión automática aplica `DiscoveryRateLimiter` con backoff exponencial acotado (`2s` a `60s`, máximo 1024 entradas rastreadas).
  - El servidor QUIC limita handshakes concurrentes (`64` simultáneos, timeout de **5 s**) y streams unidireccionales concurrentes (`64` globales / `12` por par), y rechaza streams de vídeo remoto antes de reservar memoria si no pertenecen al par y `session_id` autorizados tras consentimiento explícito.
  - Los comandos de control remoto (`Start`, `Reject`, `Cancel`, `Stop`) validan par activo y `session_id`, las capacidades remotas exigen estrictamente `CAP_REMOTE_DESKTOP`, y los anuncios de envío de archivos exigen aceptación explícita (`accepted == true`, autoaceptación restringida únicamente a contactos `VerifiedPinned` y sin archivos peligrosos), reserva atómica de cuotas de ofertas pendientes (`8` por par / `64` globales, TTL `10 min`), deduplicación con tope de chunks duplicados (`8` por transferencia), límite de `10 GiB` por transferencia y reserva libre mínima de `64 MiB` en disco.
- **Endurecimiento de asistencia y control remoto (`0.2.3+` / `0.2.4`):**
  - El control remoto valida la coherencia `scancode`/`virtual_key`/`extended` antes de inyectar pulsaciones, bloquea atajos críticos (`Win+L`, `Ctrl+Alt+Supr`, `Ctrl+Alt+Shift+L`, `Ctrl+Alt+End`) independientemente del orden de pulsación y rechequea la elevación UAC/escritorio seguro y la ventana en primer plano dentro de cada lote.
  - Las concesiones de control caducan a los `30 min`, el portapapeles (texto ≤ `64 KiB` o imagen RLE ≤ `2 MiB` / `4096×4096`) solo se habilita si el solicitante lo pidió y mientras la concesión siga vigente, el freno de emergencia queda enclavado (*latch*) hasta una nueva concesión explícita y se liberan las teclas retenidas en toda salida, revocación o expiración.
  - La puerta `authorized_remote_input` se aplica tanto en el stream dedicado de entrada como en `InputEventBatch` del canal de control; los cambios de monitor exigen consentimiento explícito del anfitrión (TTL `30 s`, nunca en *Solo ver* y sin conmutar silenciosamente si el monitor desaparece); las solicitudes entrantes tienen *cooldown* por par; la píldora de control aplica `WDA_EXCLUDEFROMCAPTURE` para no exponerse en la captura DXGI; y la revocación es atómica (si falla, no se oculta el estado de control ni se muestra *Solo ver*).
- **Integridad de transferencias y seguridad de rutas:**
  - Los archivos y carpetas transferidos se verifican mediante hashes **BLAKE3**, las rutas relativas se sanean frente a *path traversal*, nombres reservados de Windows, enlaces simbólicos o *junctions* NTFS, las transferencias simultáneas aislan sus temporales `.part` por `transfer_id`, la lista de extensiones de riesgo incluye ejecutables, scripts, macros, contenedores/archivos y manejadores de shell (`.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.dmg`, `.wim`, `.docm`, `.xlsm`, `.pptm`, `.library-ms`, `.search-ms`, `.settingcontent-ms`, etc.), y cada descarga completada en Windows recibe el flujo NTFS **`Zone.Identifier` (`ZoneId=3`)** emitiendo un aviso explícito (`FileSecurityWarning`) si el marcado falla.
- **Historial SQLite (`history.sqlite`) — compromiso de diseño:**
  - El historial local en `history.sqlite` se guarda sin cifrado de base de datos para habilitar búsqueda instantánea (`Ctrl+K` / `Ctrl+F`) y cola offline sin depender de SQLCipher nativo en Windows. En equipos compartidos o entornos sensibles se recomienda activar **Modo efímero / incógnito** (`--ephemeral`) o desactivar el guardado de historial en **Opciones -> Red y datos**.

## Compatibilidad de protocolo

- `PROTOCOL_VERSION = 2` (`ALPN laneco/2`) introduce mTLS obligatorio, firmas ligadas al exporter TLS, AAD en canales cifrados, identidad compuesta en reacciones/fijados y sincronización de membresía.
- **No es interoperable** con nodos `PROTOCOL_VERSION = 1` (`laneco/1`); ambos extremos rechazan beacons y conexiones de versión distinta.

## Reportar una vulnerabilidad

Si descubres un fallo de seguridad (por ejemplo, en validación TOFU/mTLS, cifrado de canales, manejo de rutas de archivos o transporte QUIC):

1. **No abras un Issue público** con los detalles de explotación.
2. Utiliza la pestaña **Security -> Advisories -> Report a vulnerability** en GitHub (*Private vulnerability reporting*) si está habilitada en el repositorio, o contacta al mantenedor de forma privada adjuntando:
   - Descripción del problema e impacto potencial.
   - Versión o commit afectado.
   - Pasos reproducibles o prueba de concepto mínima.
3. Trabajaremos para confirmar el reporte lo antes posible, publicar un parche subiendo primero la versión y `CHANGELOG.md` con CI en verde antes de crear el tag `vX.Y.Z` correspondiente, y coordinar la divulgación responsable en GitHub Releases.
