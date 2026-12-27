# Registro de cambios (Changelog)

Todos los cambios notables de **LanEco** se documentan en este archivo.
El formato está basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y este proyecto sigue [Versionado Semántico](https://semver.org/lang/es/).

## [Sin publicar]

> **Remediación completa de auditoría (base `acf566d`, CI #232):** endurecimiento de voz, TOFU, UAC, píldora flotante, caché de Quick Sync, caducidad de entrada, límites de ritmo/tamaño, descubrimiento UDP firmado, validación de chunks, copias de codificación, limpieza de huérfanos y pruebas de comportamiento. No se publica release todavía; requiere verificación en PC reales con Windows.

### Seguridad
- **Voz ligada estrictamente al par y llamada autorizada:** `NetCommand::SetAuthorizedVoiceCall` filtra tramas y señales no-`Offer` en el núcleo de red; la UI y la reproducción validan coincidencia exacta de `PeerId` y `call_id`, liberando micrófono y altavoz (`LiveVoicePlayback`) al rechazar, colgar, desconectar o cerrar la app, y evitando clonar cada bloque PCM al reproducir.
- **TOFU estricto con bloqueo ante cambio de clave:** cualquier `TofuDecision::PinnedKeyMismatch` bloquea la conexión en cliente y servidor exigiendo reconfirmación manual explícita; los avisos urgentes en No Molestar y el acceso al portapapeles verifican coincidencia exacta de `PeerId` y estado `VerifiedPinned`.
- **Confirmación previa dentro de LanEco antes del aviso UAC:** al pulsar *Relanzar como administrador* ante una ventana elevada, la aplicación muestra primero los botones *Confirmar reinicio* y *Cancelar* dentro del propio aviso y solo invoca UAC tras confirmación explícita (`UacRelaunchConfirmState`).
- **Descubrimiento LAN firmado y anti-replay:** los anuncios UDP incluyen `timestamp_unix_s` y firma **Ed25519** con etiqueta de dominio, validando ventana de reloj (`±120 s`), caché anti-replay de `(PeerId, nonce)` y limitación de paquetes por IP (`10/s`) y global (`120/s`) antes de deserializar. *(Requiere nodos actualizados para autodescubrimiento UDP.)*
- **Caducidad de entrada y límites DoS en red:** `HostInputGuard` añade `sent_ms` con compensación de desfase mínimo de reloj, descarta lotes de sesiones distintas, fuera de orden o mayores de `250 ms` dejando pasar siempre `ReleaseAll`, y `SlidingWindowLimiter` acotado en memoria protege voz, señalización, control remoto y portapapeles (con tope `MAX_CLIPBOARD_SYNC_BYTES` también al enviar).
- **Transferencias por chunks validadas:** `ChunkCoverage` sustituye el conjunto sin rangos para exigir alineación a `FILE_CHUNK_SIZE`, rechazar solapamientos parciales, limitar duplicados (`MAX_DUPLICATE_CHUNKS_PER_TRANSFER = 8`), exigir cobertura total y verificar `bundle_blake3` cuando está presente antes de entregar archivos.

### Corregido y optimizado
- **Píldora flotante sin carreras ni huérfanos:** serialización de creación de hilo/HWND con `PILL_INIT_LOCK`, contador de generación para descartar `MSG_SHOW`/`MSG_UPDATE` tardíos tras ocultar, preservación de estado al mostrar, reubicación y reaplicación de `WDA_EXCLUDEFROMCAPTURE` en `WM_DISPLAYCHANGE`, y destrucción limpia (`destroy_layered_pill`) al salir.
- **Quick Sync sin bloqueo permanente:** `FAILED_MFTS` pasa a `MftNegativeCache` con expiración temporal (`180 s`) y reinicio automático al iniciar o cerrar sesión (`reset_mft_negative_cache`).
- **Menos copias en ruta caliente:** reutilización del `IMFMediaBuffer` de entrada en `MfVideoEncoder::encode` y entrega sin `.clone()` en `VoiceFrameReceived`.
- **Limpieza de temporales huérfanos:** `sweep_stale_laneco_part_files` elimina al arrancar solo archivos regulares `.laneco.<id>.part` mayores de 24 h.
- **Pruebas de comportamiento:** se añaden pruebas reales para `HostInputGuard`, `UacRelaunchConfirmState`, `SlidingWindowLimiter`, `ChunkCoverage`, `BeaconReplayCache`/firmas UDP, `MftNegativeCache`, `PillLifecycleState` y `sweep_stale_laneco_part_files`, sustituyendo aserciones frágiles por substring en `audit_hardening_invariants`.

### Pendiente de probar en PC reales (Windows)
- Llamada de voz entre dos PC: verificar corte instantáneo de micrófono/altavoz al colgar, rechazar y desconectar cable/Wi-Fi.
- TOFU: alterar la clave fijada de un contacto de prueba y comprobar bloqueo + aviso claro.
- UAC: intentar controlar una ventana elevada, confirmar dentro de LanEco y validar el diálogo UAC y el reinicio limpio.
- Píldora: probar cambios de monitor/resolución, alternancia rápida mostrar/ocultar y ausencia de píldora en el vídeo recibido y al cerrar.
- Quick Sync: confirmar en Intel UHD que se detecta HW/SW con honestidad y que un fallo temporal se reintenta al iniciar una nueva sesión o vencer la caché.
- Descubrimiento UDP, portapapeles, chunks grandes y salida limpia sin procesos ni `.part` huérfanos.

---

## [0.2.4] - 2026-12-26

> **Correcciones tras pruebas reales PC↔Lenovo en control remoto, portapapeles, transferencias y diagnóstico:** mantiene compatibilidad de red **v2 (`laneco/2`)** con nodos `0.2.1+` bajo licencia MIT limpia.

### Añadido
- **Portapapeles con imagen, `Ctrl+V` en chat y sincronización remota:** detección de imágenes (`CF_DIB`/`CF_DIBV5`/`CF_BITMAP` y formato nativo `"PNG"`), pegado directo con `Ctrl+V` / `Shift+Insert` en el cuadro de mensajes, envío desde *Compartir portapapeles* cuando el portapapeles contiene una imagen, y nuevo payload remoto `ClipboardImageSync` con codificación PackBits RGBA sin pérdidas (tope `2 MiB` en cable / `4096×4096`) y anti-bucle BLAKE3.
- **Trazas de depuración completas con rotación automática:** registro `info`/`warn`/`error` para acciones clave de interfaz (aceptar/rechazar/pausar/cancelar/quitar transferencias, envíos, portapapeles sin texto sensible, solicitudes y concesiones de control remoto, conexión/desconexión de pares, calidad y ajustes adaptativos), rotación en vivo de `laneco-debug.log` por tamaño (`8 MiB` × 3 archivos históricos) y poda automática de logs diarios (`laneco.log.*`, últimos 7 días).

### Corregido
- **Píldora de control excluida de la captura DXGI:** tanto la ventana flotante nativa (`LanEcoLayeredPill`) como su respaldo Slint aplican `SetWindowDisplayAffinity(..., WDA_EXCLUDEFROMCAPTURE)` con respaldo `WDA_MONITOR`, manteniéndose visibles en el equipo compartido sin aparecer dentro del vídeo transmitido al visor.
- **Control adaptativo estable priorizando 60 fps:** histéresis real con periodo de gracia inicial (`4 s`), confirmación sostenida (`4 s` / racha `3` para bajar; `10 s` / racha `5` para recuperar) y enfriamientos (`6 s` al degradar, `15 s` al subir); reduce primero el *bitrate* en vivo mediante `ICodecAPI` sin reiniciar el codificador ni el decodificador, escala resolución manteniendo `60 fps` cuando el códec es HW y solo recorta FPS (`30 -> 15`) como último recurso.
- **Intel Quick Sync MFT (`0x80004005`) y caché negativa de códecs:** desbloqueo explícito de `MF_TRANSFORM_ASYNC_UNLOCK` sobre `IMFActivate` antes de `ActivateObject()`, registro de atributos D3D11/async y CLSID para diagnóstico, lista negativa por sesión de MFTs/licencias fallidas (QSV/HEVC) para no reintentar cada cambio de resolución o sesión, y anuncio honesto como **SW** cuando el codificador HW cae a software.
- **Botones Aceptar y Rechazar en transferencias entrantes:** nuevo `TransferIdRegistry` bidireccional de 64 bits (`u64 <-> i32`) en la UI para evitar la pérdida de los 32 bits altos al convertir IDs a Slint, actualización inmediata de estado en la fila al pulsar Aceptar/Rechazar/Cancelar y prueba unitaria de regresión.

---

## [0.2.3] - 2026-12-26

> **Actualización de auditoría de seguridad, control remoto y estabilidad:** mantiene compatibilidad de red **v2 (`laneco/2`)** con nodos `0.2.1+` y endurece la validación de entrada remota, el consentimiento al cambiar de monitor, la captura/vídeo, los canales protegidos, las cuotas de transferencia y la píldora flotante.

### Añadido
- **Control remoto total consentido (Fases 2A–2D):**
  - **Consentimiento en dos niveles y auditoría (2A):** toda sesión inicia en *Solo ver*; el control de ratón, teclado y portapapeles requiere una segunda aceptación explícita con casilla de portapapeles desmarcada por defecto, y registra cada sesión (quién, nivel, inicio, fin, duración y motivo) en SQLite (`remote_audit_log`), consultable en *Ajustes > Asistencia remota*.
  - **Inyección Win32 segura y multi-monitor/DPI (2B):** `SendInput` con `KEYEVENTF_SCANCODE`, coordenadas virtuales normalizadas con `MOUSEEVENTF_VIRTUALDESK` (`SM_*VIRTUALSCREEN`) y conciencia DPI Per-Monitor v2; detección de escritorio seguro/UAC (`OpenInputDesktop` / `TokenElevation`), filtro de atajos críticos de sesión, watchdog anti-teclas retenidas y freno de emergencia global `Ctrl+Alt+Shift+L` que devuelve la sesión a *Solo ver*.
  - **Visor interactivo, píldora de control y portapapeles anti-bucle (2C):** captura de ratón (incl. botones laterales y rueda), teclado y barra de atajos seguros en el visor integrado y separado (`Ctrl+Alt` libera el foco, `Ctrl+Alt+Fin` cierra); píldora flotante persistente diferenciada en ámbar (*«está controlando tu equipo»*) con **Detener control** y **Desconectar**; sincronización bidireccional de texto UTF-8 (límite `64 KiB`, manual o toggle) con anti-bucle por hash BLAKE3; e indicador **Controlando** en las cabeceras y barra de estado del visor.
  - **Stream de entrada dedicado, escalera 60/30/20/15, *dirty rects* y cambio de monitor en caliente (2D):** canal unidireccional QUIC prioritario (`LNRI` / `LNRCI`) independiente del vídeo (`LNRV`) con `MouseMove` coalescido a ~120 Hz (*latest-move-wins*) y envío inmediato para clics, rueda, teclas y `ReleaseAll`; escalera adaptativa `60 -> 30 -> 20 -> 15` que reduce resolución y bitrate antes de bajar FPS; filtrado de fotogramas sin cambios en regiones recortadas mediante DXGI `GetFrameDirtyRects`; telemetría en vivo con RTT, tiempo de decodificación y nivel adaptativo; y cambio de monitor en caliente (`SwitchMonitorRequest` -> `SourceChanged` + `MonitorLayout`) reiniciando el capturador DXGI sin cortar la sesión.
  - **Licencia MIT limpia:** implementación propia sin código AGPL externo.
- **Capturas automáticas de interfaz (`--snapshot <CARPETA>`):** modo offline con el renderizador por software de Slint (`MinimalSoftwareWindow`) sin ventana real, red ni SQLite, que genera PNG en oscuro y claro de chat, asistencia *Solo ver*, control total con píldora flotante, ajustes y modales usando únicamente datos ficticios. Integrado en GitHub Actions (`ci.yml`) como artefacto `laneco-ui-snapshots`.

### Seguridad
- **Validación de entrada y atajos críticos:** verificación de coherencia entre `scancode`, `virtual_key` y bandera `extended` (`validate_key_coherence`); bloqueo independiente del orden de pulsación para `Win+L`, `Ctrl+Alt+Supr`, `Ctrl+Alt+Shift+L` y `Ctrl+Alt+End` (incl. variantes falseadas); rechequeo de elevación UAC y ventana en primer plano **dentro de cada lote** de entrada; freno de emergencia con enclavamiento (*latch*) hasta nueva concesión y liberación de teclas retenidas en toda salida, revocación o expiración.
- **Consentimiento explícito para cambio de monitor:** cambiar el monitor compartido exige aprobación específica en un diálogo dedicado del equipo anfitrión (expira en 30 s) y nunca se aprueba en *Solo ver*; si el monitor elegido desaparece, la operación falla con aviso explícito sin compartir otro monitor en silencio.
- **Portapapeles, expiración y puerta en canal de control:** las concesiones de control caducan a los 30 minutos (`REMOTE_CONTROL_GRANT_TTL`); el portapapeles solo se concede si el solicitante lo pidió y sigue vigente; la comprobación `authorized_remote_input` se aplica también a `InputEventBatch` en el canal de control; se exige estrictamente `CAP_REMOTE_DESKTOP` sin omisión por `capabilities != 0`; y se aplica cooldown por par a solicitudes entrantes.
- **Canales protegidos y `#Main` coherente:** comparación insensible a mayúsculas (`is_main_channel`) para `#Main` y bloqueo tanto al enviar como al recibir de `DeleteMessage`, `PinMessage`, `Nudge`, `TypingIndicator` y `FileOffer` en canales con contraseña sin cifrado específico en `v2`.
- **Transferencias, tipos peligrosos y `Zone.Identifier`:** reserva atómica de cuota de `FileOffer` bajo un único bloqueo de escritura; deduplicación y tope de chunks duplicados por transferencia (`MAX_DUPLICATE_CHUNKS_PER_TRANSFER = 8`); lista ampliada de extensiones de riesgo incluyendo archivos/contenedores/macros y manejadores de shell (`.zip`, `.rar`, `.7z`, `.tar`, `.gz`, `.dmg`, `.wim`, `.docm`, `.xlsm`, `.pptm`, `.library-ms`, `.search-ms`, `.settingcontent-ms`, etc.); y aviso explícito (`NetEvent::FileSecurityWarning`) si falla el marcado NTFS `Zone.Identifier`.

### Corregido
- **Topes negociados, adaptativo y *pacing* 60 fps:** `RemoteQuality::profile_limits_for_source` ahora acota estrictamente `Low`, `Medium`, `High` y `Auto` con `.min` frente a la capacidad negociada; el controlador adaptativo responde más rápido y opera también en modo manual; y el *pacing* de fotogramas calcula `1_000_000_000 / fps` con precisión de nanosegundos.
- **Pool NV12, primer fotograma quieto y respaldo GDI/RGB565:** pool rotatorio de 3 texturas NV12 con `Flush()` explícito tras `VideoProcessorBlt`; primer fotograma garantizado en pantalla quieta cuando DXGI informa `Unchanged`; fallo explícito cuando el área de ventana o monitor es `<= 0`; respaldo GDI por región de escritorio para ventanas entre monitores o salidas negras; y validación de desbordamiento de *run-length* en el decodificador RGB565+RLE.
- **Captura de `Esc` y `Ctrl+F`/`Ctrl+K`:** durante una sesión de control con captura de entrada activa, `Esc`, `Ctrl+F` y `Ctrl+K` se reenvían al equipo remoto en lugar de interceptarse localmente.
- **Píldora flotante, revocación atómica y huecos de UI:** ancho de píldora ampliado en modo control (`548 px` nativos / `568 px` Slint) sin recortes ni solapamientos; revocación atómica que **no** muestra *Solo ver* si falla el bloqueo o la revocación; botón de solicitud pendiente interactivo (*«Cancelar solicitud»*); etiqueta *«Monitor»* y tooltip actualizado en el selector de monitor; y modal de consentimiento para cambio de monitor con cierre por `Esc`.

---

## [0.2.2] - 2026-12-25

> **Actualización de endurecimiento y fiabilidad:** mantiene compatibilidad de red **v2 (`laneco/2`)** con nodos `0.2.1` y refuerza el consentimiento de transferencias y asistencia remota, la protección DoS, la estabilidad del transporte QUIC y la cadena de suministro CI/Release.

### Seguridad
- **Consentimiento estricto en archivos entrantes:** Los datos de archivo (`FileChunk` / `FileComplete`) ahora solo se aceptan tras confirmación explícita del envío (`accepted == true`) y validando coincidencia de `transfer_id` y par propietario en cada trama (`FileOffer`, `FileAccept`, `FileReject`, `FileCancel`, `FileChunk`, `FileComplete`). La autoaceptación queda restringida únicamente a contactos verificados (`VerifiedPinned`) y nunca se activa si la oferta incluye ejecutables o archivos de riesgo.
- **Consentimiento y sesión exacta en asistencia remota:** El inicio de recepción (`Start`) solo progresa si existe una petición aceptada o solicitud explícita de visualización (`AcceptedWaitingStream` o `AskToView`), y los eventos `Accept`, `Reject`, `Cancel`, `Stop` y flujos de vídeo validan estrictamente par activo y `session_id`.
- **Bloqueo de acciones en claro en canales con contraseña:** En canales protegidos con contraseña, las acciones que en protocolo v2 aún no cuentan con cifrado específico (`EditMessage`, `ChannelTopic`, `ReactionToggle`, `PollCreate`, `VotePoll`) quedan bloqueadas tanto al emitir como al recibir, mostrando un aviso explícito (`ChannelSecurityWarning`) hasta su soporte cifrado en protocolo `v3`. Los mensajes de chat (`ChannelMessage`) mantienen su cifrado ChaCha20-Poly1305 compatible con `0.2.1`.
- **Protección en Windows (`Zone.Identifier`), tipos peligrosos y enlaces:** Las descargas completadas reciben el flujo NTFS `Zone.Identifier` (`ZoneId=3`), se amplía la lista de extensiones ejecutables o de script peligrosas (`.ps2`, `.psc1`, `.psm1`, `.psd1`, `.msix`, `.appx`, `.url`, `.iso`, `.vhd`, `.vhdx`, `.jar`, `.py`, `.sys`, etc.) y se rechazan archivos o directorios origen que sean enlaces simbólicos o *junctions*.
- **Respaldo atómico de identidad (`identity.key.bak`):** Al guardar la identidad criptográfica se usa reemplazo atómico con copia `.bak` y recuperación automática si el archivo principal falta o resulta corrupto.

### Fiabilidad
- **Lectura/escritura QUIC separadas y *cancel-safe*:** La sesión de control por par divide el lector secuencial y el escritor en tareas independientes sin lecturas parciales abortadas por `select!`, con limpieza determinista de estado al desconectar y envíos de difusión no bloqueantes (`try_send`) para evitar bloqueos por pares lentos.
- **Anti-replay sin falsos rechazos por reloj:** Se elimina la ventana estricta de deriva horaria manteniendo la deduplicación deslizante por par (`PeerReplayWindow`, 4096 IDs).
- **Validación estricta de versión y capacidades en handshake:** El servidor verifica `PROTOCOL_VERSION` y `CAP_BASE` antes de emitir `HandshakeAck` aceptado, y el cliente valida `protocol_version` antes de aceptar la sesión.
- **Aislamiento de temporales `.part`:** Las descargas simultáneas usan nombres temporales únicos con `transfer_id` (`<archivo>.laneco.<id>.part`).

### Protección frente a abusos y DoS
- **Límites en streams unidireccionales y vídeo remoto:** Semáforos de concurrencia global (`64`) y por par (`12`) para streams QUIC entrantes; los streams de vídeo remoto comprueban la sesión autorizada inmediatamente tras decodificar la cabecera de 34 bytes, antes de reservar memoria para el *payload*.
- **Cuotas y comprobación de espacio en transferencias:** Tope de `10 GiB` por transferencia, máximo `8` ofertas pendientes por par (`64` globales) con TTL de `10 minutos`, y precomprobación en Windows de espacio libre con margen de seguridad (`64 MiB`) antes de aceptar y escribir chunks.

### Corregido

- **Sidebar derecha con redimensionado fluido en vivo:** el panel derecho se redimensiona de forma continua y fluida en vivo al cambiar el tamaño de la ventana.
- **Sidebar derecha con ancho estable sin saltos:** al ensanchar la ventana, el panel derecho mantiene un ancho estable, sin saltos en su tamaño ni en la disposición de sus elementos internos.

### Cadena de suministro y compilación
- **CI y Release reproducibles:** Se exige `--locked` en Clippy, tests, compilación y generación de licencias en GitHub Actions, se incorpora `cargo audit` en ambos flujos y se fija `taiki-e/install-action` por commit SHA completo (`v2.91.8`).
- **Limpieza del repositorio:** Eliminados archivos residuales de plantilla web (`package.json`, `metadata.json`, `public/`) y actualizada la guía de contribución (`CONTRIBUTING.md`).

---

## [0.2.1] - 2026-12-24

> **Primera release oficial:** incluye todo lo preparado durante la fase 1 (la versión interna `0.2.0` solo se usó en ensayos y no llegó a publicarse) más la corrección de minimizado a la bandeja al cerrar.

### Cambios incompatibles (Breaking Changes)
- **Protocolo de red v2 (`PROTOCOL_VERSION = 2`, ALPN `laneco/2`):** Incompatible con nodos `0.1.x` (`PROTOCOL_VERSION = 1`). Todos los equipos deben actualizar a `0.2.1`. Introduce autenticación mutua mTLS, vinculación del handshake al exporter TLS 1.3, cifrado de canales con AAD, sincronización de membresía e identidad compuesta por remitente para reacciones y fijados. Los anuncios y conexiones de nodos v1 se rechazan explícitamente.
- **Migración automática de datos locales:** Al iniciar `0.2.1` por primera vez tras una versión `0.1.x`, la identidad heredada (`identity.key` en claro) se protege automáticamente con **Windows DPAPI** (`CurrentUser`), y el historial local (`history.sqlite`) actualiza su esquema conservando mensajes y reacciones previos.

### Seguridad
- **Autenticación mutua mTLS y vinculación de sesión:** Servidor y cliente exigen certificado X.509 y firman con **Ed25519** la tupla ligada al certificado real observado y al exporter de la sesión TLS 1.3, bloqueando ataques de repetición, reflexión y MITM.
- **Cifrado de canales optimizado y anti-degradación:** En canales con contraseña, la clave se deriva una vez por `/join` con **Argon2id** y cada mensaje se cifra con **ChaCha20-Poly1305** ligado al canal, remitente e ID de mensaje. Se rechazan con aviso explícito mensajes sin cifrar en canales protegidos y viceversa.
- **Anti-replay e identidad compuesta de mensajes:** Identificadores aleatorios de red con ventana anti-replay de 4096 IDs por par, tolerancia acotada de reloj y clave compuesta por remitente para evitar colisiones en ediciones, fijados y reacciones.
- **Protección de descubrimiento y entradas QUIC:** Validación estricta de anuncios de red, limitación de reconexiones con backoff exponencial, tope de handshakes concurrentes (64) con timeout de 5 s y protección de `identity.key` con **DPAPI** y ACL NTFS *best-effort*.

### Añadido
- **Asistencia remota (fase 1 — solo ver):**
  - Permite **ver la pantalla** de un contacto **sin control remoto**, integrada en el chat privado o en una ventana independiente, siempre con **consentimiento explícito** en cada petición, opción de bloquear peticiones por contacto y corte rápido con `Ctrl+Alt+Fin` o el botón **Desconectar**.
  - **Pantalla completa real** (solo la imagen, sin barras ni bordes) con un **notch superior** centrado que aparece al pasar el cursor por el borde superior y ofrece **Volver a integrar**, **Salir de pantalla completa** y **Desconectar**. También puedes salir con la tecla `Esc`.
  - **Negociación automática de vídeo (`AV1 > HEVC > H.264`):** **AV1** se usa y se ofrece de forma manual únicamente cuando el equipo cuenta con codificador AV1 por hardware; si no, se cambia automáticamente a **HEVC** o **H.264** para priorizar fluidez y baja latencia. La lista manual de códecs en *Ajustes > Asistencia remota* muestra solo los disponibles en el equipo con una nota explicativa.
  - **Indicador flotante «te están viendo»:** píldora arrastrable y minimizable siempre encima mientras compartes pantalla (oculta de la barra de tareas y `Alt+Tab`), con duración en vivo y botón **Desconectar**. Incluye una opción persistente en *Ajustes > Asistencia remota* para **ocultar** el indicador en la sesión actual y en futuras.
  - **Control adaptativo consciente de pantalla quieta:** evita degradar resolución, bitrate o FPS objetivo cuando la pantalla no cambia (sin cola, RTT alto ni descartes), mantiene el objetivo de 60 fps en hardware y recupera con rapidez al volver el movimiento.
- **Menú contextual «Enviar con LanEco» en el Explorador de Windows:** Integración opcional sin privilegios de administrador (`HKCU`, activada por defecto y configurable en *Ajustes > General*) para archivos y carpetas con soporte multiselección, reutilizando la instancia abierta y mostrando un selector de contactos conectados.
- **Submenú «Enviar mensaje a…» en la bandeja del sistema:** Acceso rápido desde el icono de bandeja a los contactos conectados en ese momento (o aviso *«Sin clientes conectados»* cuando no hay nadie en línea).
- **Minimizar a la bandeja al cerrar (opcional):** Nueva opción *«Al cerrar, minimizar a la bandeja del sistema»* (desactivada por defecto) que mantiene LanEco conectado y cualquier sesión remota en curso, mostrando un aviso la primera vez.
- **Llamadas de voz P2P y Push-to-Talk (PTT):** Audio en tiempo real sobre **QUIC** cifrado con barra de llamada compacta, temporizador, indicador de voz activa, silencio rápido y modo continuo o Push-to-Talk (`F9` por defecto).
- **No Molestar Inteligente y Auto-Away:** Programación horaria (`HH:MM`), detección automática de aplicaciones en pantalla completa en Windows y excepción opcional para avisos urgentes de contactos verificados **TOFU**.
- **Búsqueda global (`Ctrl+K`), búsqueda en chat (`Ctrl+F`) y mensajes fijados:** Búsqueda SQLite instantánea entre canales, chats privados, remitentes y archivos, junto con banner superior de mensajes fijados sincronizados entre pares.
- **Reacciones con emoji, encuestas y formato Markdown:** Barra rápida de reacciones con conteo en vivo, encuestas interactivas (`/poll`) con opción única o múltiple, y bloques de código (` ```lang `) con insignia de lenguaje y botón de copiado.
- **Cola de mensajes offline y entrega diferida:** Envío automático y confirmación doble check (ACK) al reconectarse el contacto.
- **Buzón compartido en LAN y Portapapeles TOFU:** Pestaña *Buzón* en el panel derecho para publicar/descargar archivos en la red local o compartir texto del portapapeles únicamente con pares verificados.
- **Diseño nativo Fluent 2 + Expressive:** Tokens centralizados en modo **Sistema / Claro / Oscuro**, soporte automático de **Reduce Motion** en Windows y ocultación responsiva de los paneles laterales en ventanas estrechas.

### Corregido
- **Bandeja del sistema («Al cerrar, minimizar a la bandeja»):** Corregido el cierre del proceso al pulsar **X** con la opción activada; la ventana principal ahora se oculta manteniendo el bucle de eventos activo y las sesiones en curso hasta restaurarla desde el icono de bandeja o elegir **Salir** en el menú contextual, manteniendo también el correcto funcionamiento de *«Iniciar minimizado en el área de notificaciones»*.
- **Estabilidad y nitidez de la asistencia remota:** Alineación vertical uniforme de botones en las barras del visor (integrado y separado), descarte de cuadros antiguos sin bloquear la recepción, unificación de etiquetas a **Desconectar**, diagnóstico claro cuando un códec no está disponible en el equipo y corrección de bucles de reconexión redundantes cuando la sesión ya está establecida.
- **Panel derecho en ventanas estrechas:** Al abrirse como superposición, comienza debajo de la cabecera del chat para no tapar los botones de llamada ni asistencia remota, manteniendo el cierre al pulsar fuera.
- **Tema, popovers y proporciones estables:** Calibración separada de modos Claro/Oscuro/Sistema, popovers de adjuntos y emojis delimitados con tooltips bien anclados, ancho fijo del botón de detalles en la cabecera y proporciones estables en las pestañas `Detalles` / `Envíos` / `Buzón` al redimensionar.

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
