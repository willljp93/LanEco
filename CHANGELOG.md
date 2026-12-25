# Registro de cambios (Changelog)

Todos los cambios notables de **LanEco** se documentan en este archivo.
El formato está basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y este proyecto sigue [Versionado Semántico](https://semver.org/lang/es/).

## [No publicado]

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
