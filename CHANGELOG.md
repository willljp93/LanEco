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
- **Asistencia remota asimétrica (pantalla en blanco de PC principal a portátil):** Se eliminó el bloqueo indefinido en `GetEvent` de Media Foundation (`MF_EVENT_FLAG_NO_WAIT`), se añadió respaldo automático y visible a **GDI** cuando DXGI detecta formatos HDR/10 bits no compatibles, caída automática de codificador hardware estancado a **H.264 por software** sin cortar la sesión, cambio dinámico de códec en el visor (`CodecSwitch`), límite de espera de 1,5 s en envíos QUIC de vídeo para evitar bloqueos y vigilante de primera imagen (pide keyframe a los 3 s y renegocia a H.264 por software a los 6 s). Se añadieron diagnósticos claros en lenguaje llano en el registro de la aplicación.
- **Ventana separada del visor remoto:** Sigue siempre el tema claro/oscuro, el material y el acento de la aplicación desde el primer instante (sin fondo oscuro al abrir en modo claro), usa botones redondeados Fluent 2 con iconos y tooltips iguales al visor integrado, y reintenta fijar el icono de LanEco en la ventana y la barra de tareas.
- **Visor integrado en el chat:** Mismos botones redondeados, icono de ojo, selector segmentado de calidad y botón **Cortar** con icono que la ventana separada (sin selector desplegable ni botón cuadrado), con cabecera que recorta títulos largos con puntos suspensivos y aviso explicando por qué `−`/`+` están desactivados en modo *Ajustar*.
- **Menú de asistencia, solicitud y selector de pantalla:** El menú de asistencia se ensancha y permite dos líneas para no cortar *«Bloquear peticiones de este contacto»*; el diálogo de solicitud añade avatar con iniciales, insignia de ojo y botones **Rechazar**/**Aceptar** con contraste alto; el selector de pantalla incorpora miniaturas visuales de monitor/ventana, una sola línea de detalle sin texto duplicado y desplazamiento visible cuando hay más de cuatro opciones.
- **Indicador «Te están viendo»:** Píldora acrílica única con esquinas redondeadas nativas de Windows y botón **Cortar** integrado con icono, ahora **arrastrable** a cualquier punto de la pantalla y **minimizable** a un círculo compacto con ojo y punto (se expande al pulsar o al mantener el ratón 380 ms), guardando posición y estado dentro del área visible de la pantalla. `Ctrl+Alt+Fin` sigue cortando al instante.
- **Panel derecho en ventanas estrechas:** Al abrir *Detalles / Envíos / Buzón* como superposición, empieza debajo de la cabecera del chat para no tapar los botones de llamada ni asistencia remota, manteniendo el cierre al pulsar fuera.
- **Submenú «Enviar mensaje a…» en la bandeja del sistema:** El menú de clic derecho del icono de bandeja ahora incluye el submenú *«Enviar mensaje a…»* con los clientes conectados en ese momento (actualizado automáticamente y al abrir el menú), o *«Sin clientes conectados»* deshabilitado cuando no hay nadie en línea. Al elegir un contacto, LanEco se abre directamente en su chat privado listo para escribir.
- **Minimizar a la bandeja al cerrar (opcional y desactivado por defecto):** Nueva opción *«Al cerrar, minimizar a la bandeja del sistema»* (`close_to_tray = false` por defecto). Si se activa, cerrar oculta la ventana manteniendo LanEco conectado y cualquier sesión remota en curso, muestra un aviso la primera vez y permite abrir, cambiar estado o salir limpiamente desde el icono de bandeja.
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
