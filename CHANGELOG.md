# Registro de cambios (Changelog)

Todos los cambios notables de **LanEco** se documentan en este archivo.
El formato está basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y este proyecto sigue [Versionado Semántico](https://semver.org/lang/es/).

## [No publicado]

### Cambios incompatibles (Breaking Changes)
- **Protocolo de red `PROTOCOL_VERSION = 2` (ALPN `laneco/2`):** Cambio incompatible con nodos `0.1.0` (`PROTOCOL_VERSION = 1`) para introducir mTLS obligatorio, vinculación de handshake al exporter TLS 1.3, cifras de canal con AAD, sincronización de membresía y payload compuesto `(target_sender_peer_id, target_msg_id)` en reacciones y fijados. Los beacons y conexiones v1 se rechazan explícitamente.
- **Migración automática de datos locales:** Al iniciar por primera vez esta versión, `identity.key` heredado (32 bytes en claro) se migra automáticamente a almacenamiento protegido por **DPAPI** en Windows (`LanEco.Identity.v2`), y `history.sqlite` migra su esquema añadiendo `sender_peer_full` y clave primaria compuesta en `message_reactions` conservando mensajes y reacciones previos.

### Seguridad
- **Autenticación mutua mTLS y handshake ligado al canal real:** El servidor y el cliente exigen certificado X.509 autofirmado (`P2pClientCertVerifier` / `P2pServerCertVerifier`), extraen material de sesión TLS 1.3 (`EXPORTER-laneco-handshake-v2`) y firman con Ed25519 la tupla con rol explícito (`CLIENT:`/`SERVER:`), hash BLAKE3 del certificado real observado en `conn.peer_identity()` y exporter TLS, bloqueando ataques de repetición, reflexión y MITM.
- **Cifrado de canales optimizado y con AAD (`ChaCha20-Poly1305` + `Argon2id`):** La clave de 256 bits se deriva una única vez por `/join` con salt determinístico por canal (`LANECO_CHANNEL_SALT_V2:`), se cachea en sesión y cifra cada mensaje con AAD `(canal, sender_peer_id, msg_id)` y límite de descifrado de 40 ops/s por par.
- **Enrutamiento de canales por membresía y anti-downgrade:** Sincronización de membresía (`ChannelMembershipSync` / `ChannelMembershipUpdate`) para enviar mensajes de canal solo a pares miembros, y rechazo explícito con alerta en UI ante tramas `PlainText` en canales protegidos con contraseña o `Encrypted` en canales sin clave.
- **Anti-replay e identidad compuesta de mensajes:** IDs de red aleatorios CSPRNG de 63 bits no nulos (`OsRng`), ventana anti-replay de 4096 IDs por par con comprobación de deriva temporal (`+5 min` / `-10 min`), deduplicación de `PrivateMessage` en receptor y clave compuesta `(sender_peer_full, wire_msg_id)` en almacenamiento, red y UI para evitar colisiones entre pares.
- **Endurecimiento de descubrimiento y entradas QUIC:** Validación estricta de beacons (`peer_id == BLAKE3(pubkey)`, `quic_port >= 1024`, IP origen válida), `DiscoveryRateLimiter` con backoff exponencial acotado (`2 s`–`60 s`, máx. 1024 entradas), semáforo de 64 handshakes entrantes simultáneos con rechazo inmediato del exceso y timeout total de 5 s por handshake.
- **Protección de identidad en reposo:** Cifrado de `identity.key` con **Windows DPAPI** (`CryptProtectData`, ámbito `CurrentUser`) y restricción NTFS *best-effort* sobre el directorio de perfil mediante `icacls`.

### Arquitectura, CI y limpieza
- **Modularización del núcleo y códecs:** División de la capa de red en `src/core/net/{mod.rs, discovery.rs, transfers.rs}` y extracción de los códecs y utilidades de mensajes desde `src/main.rs` a `src/message_codec.rs` (como primer paso incremental para desacoplar futuros handlers de interfaz de `main.rs`).
- **Endurecimiento de cadena de suministro en CI/CD:** Fijación de todas las GitHub Actions por SHA de commit completo en `.github/workflows/ci.yml` y `release.yml`, incorporación de `.github/dependabot.yml` (actualizaciones semanales para `cargo` y `github-actions`) y eliminación de archivos residuales de plantilla web (`package.json`, `metadata.json`, `public/`).

### Añadido
- **Llamadas de voz P2P y Push-to-Talk (PTT):** Audio en tiempo real sobre datagramas/flujos **QUIC** cifrados (`src/platform/audio.rs`) con barra de llamada compacta, temporizador, indicador de voz activa del contacto, silencio rápido, modo continuo o Push-to-Talk con tecla configurable (`F9` por defecto).
- **No Molestar Inteligente y Auto-Away:** Programación horaria (`HH:MM`), detección automática de aplicaciones en pantalla completa en Windows (`SHQueryUserNotificationState`) y excepción opcional para avisos urgentes de contactos verificados **TOFU**.
- **Búsqueda global (`Ctrl+K`), búsqueda en chat (`Ctrl+F`) y mensajes fijados:** Búsqueda SQLite instantánea entre canales, chats privados, remitentes y archivos, junto con banner superior de mensajes fijados sincronizados entre pares.
- **Reacciones con emoji y encuestas en canal:** Barra rápida de reacciones con conteo en vivo y encuestas interactivas en el chat (`/poll` o botón en el compositor) con barras de porcentaje y opción única o múltiple.
- **Formato Markdown y bloques de código:** Renderizado nativo de negritas, cursivas, código inline, enlaces y bloques delimitados (` ```lang `) con insignia de lenguaje y botón rápido de copiado.
- **Cola de mensajes offline y entrega diferida:** Almacenamiento persistente en `pending_outbox` para mensajes privados cuando el contacto está desconectado (reloj pendiente), con entrega automática y confirmación doble check (ACK) al reconectarse.
- **Buzón compartido en LAN y Portapapeles TOFU:** Nueva pestaña *Buzón* en el panel derecho para publicar y descargar archivos en la red local o compartir texto del portapapeles únicamente con pares verificados.
- Sistema de diseño integral **Fluent 2 + Expressive** en `ui/theme.slint` con tokens centralizados para superficies Mica, acrílico/desenfoque, tipografía, espaciado en base 4 px, radios diferenciados, iconos vectoriales (`FluentIcon`), `IconButton`, `SectionHeader` y `SurfaceCard`.
- Soporte nativo en Windows para **Reduce Motion** mediante `SPI_GETCLIENTAREAANIMATION` (`src/platform/windows.rs`).
- Ocultación automática responsiva del panel lateral derecho (*Detalles / Envíos / Buzón*) en ventanas estrechas (`< 960 px`), replicando el comportamiento del panel izquierdo (`< 840 px`), con anchos fijos para evitar saltos o reacomodos de elementos al redimensionar.
- Documentación completa del repositorio para GitHub (`README.md`, `CHANGELOG.md`, `LICENSE`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md` y plantillas de Issues y Pull Requests).

### Corregido
- Calibración separada de modos **Claro**, **Oscuro** y **Sistema (Automático)** para evitar mezclas de colores en Windows.
- Fijado el ancho del botón *Mostrar detalles y transferencias* en la cabecera del chat para que no se expanda innecesariamente.
- Delimitación exacta del área de los popovers flotantes de adjuntos y emojis sin oscurecer el resto de la interfaz, con efecto cristal/desenfoque opcional y tooltips anclados fuera del botón.
- Proporciones estables en las pestañas segmentadas (`Detalles` / `Envíos` / `Buzón`) al redimensionar la ventana.

---

## [0.1.0] - 2026-12-10

### Añadido
- **Mensajería P2P sin servidor** sobre **QUIC / TLS 1.3** (`quinn`, `rustls`) con soporte de canales (`#Main` y canales personalizados con cifrado opcional **ChaCha20-Poly1305** + **Argon2**), chats privados 1 a 1, respuestas citadas, edición, eliminación, reenvío y mensajes masivos prioritarios.
- **Identidad criptográfica y confianza TOFU** con claves **Ed25519**, bloqueo de pares y verificación persistente de huellas.
- **Descubrimiento automático en LAN/VLAN** mediante **mDNS (DNS-SD)**, UDP Multicast, Broadcast fallback, selección de interfaz de red (NIC) y lista de pares estáticos.
- **Transferencia segura de archivos y multimedia** con verificación de integridad **BLAKE3**, envío de carpetas completas, imágenes inline, capturas desde portapapeles, notas de voz en formato WAV y gestión de pausa/reanudación/aceptación.
- **Historial y perfiles aislados** con base de datos local **SQLite** (`rusqlite`), modo efímero/incógnito, modo portable (`--portable`) y perfiles múltiples (`--profile`).
- **Integración nativa con Windows 10/11**: notificaciones Toast nativas, bandeja del sistema (`tray-icon`), sonidos WAV personalizables por evento, inicio automático en registro HKCU, regla de firewall, detección de tema del sistema y atajo global configurable.
- **Flujos CI/CD en GitHub Actions** (`ci.yml` y `release.yml`) e instalador Windows x64 con Inno Setup (`installer/setup.iss`).
