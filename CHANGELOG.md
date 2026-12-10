# Registro de cambios (Changelog)

Todos los cambios notables de **LanEco** se documentan en este archivo.
El formato está basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y este proyecto sigue [Versionado Semántico](https://semver.org/lang/es/).

## [No publicado]

### Añadido
- **Llamadas de voz P2P y Push-to-Talk (PTT):** Audio en tiempo real sobre datagramas/flujos **QUIC** cifrados (`src/platform/audio.rs`) con barra de llamada compacta, temporizador, indicador de voz activa del contacto, silencio rápido, modo continuo o Push-to-Talk con tecla configurable (`F9` por defecto).
- **No Molestar Inteligente y Auto-Away:** Programación horaria (`HH:MM`), detección automática de aplicaciones en pantalla completa en Windows (`SHQueryUserNotificationState`) y excepción opcional para avisos urgentes de contactos verificados **TOFU**.
- **Búsqueda global (`Ctrl+K`), búsqueda en chat (`Ctrl+F`) y mensajes fijados:** Búsqueda SQLite instantánea entre canales, chats privados, remitentes y archivos, junto con banner superior de mensajes fijados sincronizados entre pares.
- **Reacciones con emoji y encuestas en canal:** Barra rápida de reacciones con conteo en vivo y encuestas interactivas en el chat (`/poll` o botón en el compositor) con barras de porcentaje y opción única o múltiple.
- **Formato Markdown y bloques de código:** Renderizado nativo de negritas, cursivas, código inline, enlaces y bloques delimitados (` ```lang `) con insignia de lenguaje y botón rápido de copiado.
- **Cola de mensajes offline y entrega diferida:** Almacenamiento persistente en `pending_outbox` para mensajes privados cuando el contacto está desconectado (reloj pendiente), con entrega automática y confirmación doble check (ACK) al reconectarse.
- **Buzón compartido en LAN y Portapapeles TOFU:** Nueva pestaña *Buzón* en el panel derecho para publicar y descargar archivos en la red local o compartir texto del portapapeles únicamente con pares verificados.
- Sistema de diseño integral **Fluent 2 + Expressive** en `ui/theme.slint` con tokens centralizados para superficies Mica, acrílico/desenfoque, tipografía, espaciado en base 4 px, radios diferenciados, iconos vectoriales (`FluentIcon`), `IconButton`, `SectionHeader` y `SurfaceCard`.
- Soporte nativo en Windows para **Reduce Motion** mediante `SPI_GETCLIENTAREAANIMATION` (`src/platform/windows.rs`) y preferencia `@media (prefers-reduced-motion: reduce)` en la vista previa web.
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
