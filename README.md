# LanEco

[![CI Windows Build](https://github.com/willljp93/LanEco/actions/workflows/ci.yml/badge.svg)](https://github.com/willljp93/LanEco/actions/workflows/ci.yml)
[![Release Windows](https://github.com/willljp93/LanEco/actions/workflows/release.yml/badge.svg)](https://github.com/willljp93/LanEco/actions/workflows/release.yml)
![Plataforma](https://img.shields.io/badge/plataforma-Windows%2010%2F11%20x64-0078D4)
![Rust](https://img.shields.io/badge/Rust-1.96%2B-orange)
![Slint](https://img.shields.io/badge/UI-Slint%201.19%20Fluent-60CDFF)
[![Made with Slint](https://img.shields.io/badge/Made%20with-Slint-2379F4?logo=Slint&logoColor=white)](https://slint.dev)
[![Licencia: MIT](https://img.shields.io/badge/Licencia-MIT-green.svg)](./LICENSE)

**LanEco** es un cliente nativo de mensajería instantánea y transferencia de archivos **P2P** para redes locales (**LAN**) y virtuales (**VLAN** / ZeroTier / Tailscale) en Windows 10/11. Está inspirado en la inmediatez clásica de *Vypress Chat*, sin servidores centrales ni cuentas externas, con identidad criptográfica **Ed25519** y transporte cifrado **QUIC (TLS 1.3)**.

---

## Características principales

- **P2P descentralizado y sin servidor:** Descubrimiento automático en red local mediante **mDNS (DNS-SD)**, **UDP Multicast**, **Broadcast fallback** y conexión directa a pares estáticos (`IP:Puerto`).
- **Cifrado y verificación TOFU:** Transporte **QUIC / TLS 1.3**, identidades **Ed25519** con fijación de confianza (*Trust On First Use*), **bloqueo automático ante cambio de clave** (exige reconfirmación manual), anuncios de descubrimiento **UDP firmados con Ed25519** y marca temporal anti-replay, bloqueo de contactos y canales protegidos por contraseña con **ChaCha20-Poly1305** + **Argon2**.
- **Chat enriquecido y productividad:**
  - Canales públicos/grupales (`#Main`, `#equipo`, etc.) y conversaciones privadas **1 a 1** con cola de envío **offline** (`pending_outbox`) y confirmación de entrega (ACK).
  - Formato **Markdown** con bloques de código (` ```lang `) y botón de copiado, respuestas citadas, edición, borrado, reenvío, mensajes **fijados**, reacciones con emoji y **encuestas** interactivas (`/poll`).
  - Búsqueda instantánea en el chat (`Ctrl+F`) y búsqueda global en el historial SQLite (`Ctrl+K`).
  - Notas de voz en formato **WAV**, envío de imágenes, capturas pegadas desde el portapapeles (incluido **`Ctrl+V`** en el cuadro de mensajes para imágenes/PNG), selector de emojis y comandos tipo IRC.
- **Llamadas de voz P2P y Push-to-Talk:** Comunicación de voz en tiempo real sobre **QUIC** cifrado, estrictamente ligada al par y llamada autorizada, con corte y liberación inmediata de micrófono y altavoz al terminar o desconectarse, en modo continuo o **Push-to-Talk** por atajo configurable (`F9`).
- **Buzón compartido y Portapapeles TOFU:** Pestaña *Buzón* para publicar/descargar archivos en la LAN y compartir portapapeles (texto o imagen) de forma segura solo con pares verificados, con límites de tamaño y ritmo y sin registrar su contenido en logs.
- **Transferencias verificadas con BLAKE3 y seguridad en Windows:** Envío y recepción de archivos individuales o carpetas completas con validación de rangos de chunks sin solapamientos ni archivos parciales dados por buenos, limpieza automática de `.laneco.<id>.part` huérfanos antiguos, control de pausa, cancelación, límite de ancho de banda, aceptación explícita (`AutoAccept` restringido a pares `VerifiedPinned` sin ejecutables peligrosos) y marcado **`Zone.Identifier`** en descargas.
- **Asistencia y control remoto (Fase 2, licencia MIT):**
  - Inicia siempre en **Solo ver**; pasar a control total (ratón, rueda, teclado y portapapeles opcional) o **cambiar el monitor compartido** exige **aceptación explícita** en el equipo anfitrión (si el monitor elegido desaparece, la operación falla con aviso sin compartir otro en silencio), con auditoría persistente en SQLite (`Ajustes > Asistencia remota`) y bloqueo opcional por contacto.
  - **Atajos y frenos inmediatos:** `Ctrl+Alt` suelta el foco de captura en el visor, `Ctrl+Alt+Shift+L` frena el control al instante en el equipo compartido con enclavamiento (*latch*) hasta nueva concesión (volviendo a *Solo ver* y liberando teclas retenidas) y `Ctrl+Alt+Fin` desconecta la sesión completa. Al capturar entrada en modo control, `Esc`, `Ctrl+F` y `Ctrl+K` llegan al equipo remoto.
  - **Indicadores permanentes excluidos de captura:** píldora flotante siempre encima marcada con **`WDA_EXCLUDEFROMCAPTURE`** (respaldo `WDA_MONITOR`, visible localmente pero invisible dentro del vídeo enviado al visor), sincronizada por generación para evitar carreras o ventanas huérfanas al cambiar de monitor o salir, diferenciada entre *Solo ver* y **control activo** (ámbar con **Detener control** y **Desconectar** y revocación atómica), más indicador **Controlando** y barra de estado/telemetría en el visor integrado o separado.
  - **Compatibilidad Windows 10/11 (multi-monitor, DPI y UAC):** inyección Win32 por `SendInput` (`KEYEVENTF_SCANCODE`) con validación de coherencia `scancode`/`virtual_key`/`extended`, bloqueo de atajos críticos independiente del orden de pulsación, caducidad de entrada remota (`250 ms`) con compensación de desfase de reloj y verificación de UAC/alcance dentro de cada lote. Ante ventanas elevadas, el reinicio como administrador pide **confirmación dentro de LanEco antes del aviso UAC** de Windows.
  - **Portapapeles seguro:** sincronización bidireccional de texto plano UTF-8 (`≤ 64 KiB`) e imágenes (`≤ 2 MiB` comprimidas en cable, hasta `4096×4096`) solo si se solicitó explícitamente y mientras la concesión siga vigente (caducidad de 30 min), con protección anti-bucle por hash **BLAKE3**.
  - **Pantalla completa real** (solo imagen, sin barras ni bordes) con un **notch superior** centrado que aparece al pasar el cursor por el borde superior y ofrece **Detener control** (cuando aplica), **Desconectar**, **Salir de pantalla completa** y **Volver a integrar**. También se sale con la tecla `Esc` (cuando no se está capturando entrada en control remoto).
  - **Transporte y vídeo adaptativo estable (60 fps):** canal QUIC prioritario dedicado para entrada (`LNRI`/`LNRCI`) con `MouseMove` coalescido a ~120 Hz, compuerta de autorización también en el canal de control y eventos fiables para clics/teclas; negociación `AV1 > HEVC > H.264` (**AV1** solo con codificador HW) con desbloqueo asíncrono MFT, caché negativa temporal con reinicio por sesión (sin bloquear Quick Sync para siempre) y reutilización del búfer de entrada en codificación CPU; filtrado DXGI `GetFrameDirtyRects` en capturas recortadas; y controlador adaptativo con histéresis real (enfriamientos y confirmación sostenida) que ajusta *bitrate* en vivo y resolución antes de tocar los `60 fps`.
- **Menú contextual «Enviar con LanEco»:** Integración con el Explorador de Windows (disponible desde la instalación sin permisos de administrador, configurable en *Ajustes > General*) para enviar archivos o carpetas seleccionadas —incluida multiselección— reutilizando la instancia abierta de LanEco.
- **Diseño nativo Windows 11 (Fluent 2 + Expressive):**
  - Interfaz nativa en **Slint 1.19 (`fluent`)** con modo **Sistema / Claro / Oscuro**, 5 colores de acento, 6 estilos de chat (*Compacto, Burbujas, Tarjetas, IRC, WhatsApp, Telegram*), efecto cristal (*Acrylic/blur*) y soporte automático de **Reduce Motion** (`SPI_GETCLIENTAREAANIMATION`).
  - Paneles laterales izquierdo (contactos/canales) y derecho (*Detalles / Envíos / Buzón*) con ocultación automática en ventanas estrechas.
- **Integración nativa con Windows:** Bandeja del sistema (*System Tray*) con submenú *«Enviar mensaje a…»*, **«Al cerrar, minimizar a la bandeja del sistema»** (opcional, manteniendo el proceso y las sesiones activas hasta elegir *Salir* en la bandeja) e **«Iniciar minimizado en el área de notificaciones»**, **No Molestar Inteligente** (horario programado, detección automática de pantalla completa y avisos urgentes TOFU verificados), notificaciones **Windows Toast**, sonidos WAV por evento, comprobación de regla de **Windows Defender Firewall**, inicio con Windows (HKCU), modo portable y perfiles múltiples aislados.

---

## Requisitos, instalación y verificación

### Requisitos mínimos
- **Sistema operativo:** Windows 10 (1809 / compilación `17763` o superior) o Windows 11 (**x64**).
- **Red:** conexión LAN o VLAN (ZeroTier / Tailscale) con tráfico UDP permitido para el puerto QUIC configurado (`45555` por omisión).
- **Asistencia remota:** Windows 10/11 con soporte Media Foundation; **AV1** requiere codificador AV1 por hardware en el equipo que comparte pantalla (de lo contrario se usa HEVC o H.264 automáticamente).
- **Compatibilidad de protocolo:** las versiones `0.2.x` usan el **protocolo v2** (`laneco/2`) y **no son compatibles** con nodos `0.1.x` (protocolo v1). En descubrimiento UDP local, esta actualización exige **firma Ed25519 y sello temporal** en los anuncios; actualiza todos los nodos para conservar el autodescubrimiento LAN.

### Instalador frente a Portable
Desde la sección [**Releases**](https://github.com/willljp93/LanEco/releases) puedes elegir el formato que prefieras (y desde [**Actions**](https://github.com/willljp93/LanEco/actions) los artefactos de prueba `laneco-win64-test-bundle`):

| Aspecto | Instalador (`LanEco-vX.Y.Z-win64-setup.exe`) | Portable (`LanEco-vX.Y.Z-win64-portable.zip`) |
| --- | --- | --- |
| Instalación | Asistente Inno Setup con accesos directos opcionales | Descomprimir y ejecutar `laneco.exe` |
| Ubicación de datos | Perfil de usuario en Windows (`AppData`) | Junto al ejecutable (`portable.flag` incluido) |
| Regla de firewall | Opción en el instalador (si se ejecuta como administrador) | Se gestiona desde LanEco o Windows Defender |
| Menú del Explorador «Enviar con LanEco» | Pensado para la copia instalada (configurable en *Ajustes > General*) | Desactivable en *Ajustes > General* si no se desea registrar en HKCU |
| Desinstalación | Desde Configuración de Windows / Agregar o quitar programas | Borrar la carpeta descomprimida |

### Aviso de Windows SmartScreen (binarios sin firma)
Los ejecutables e instaladores de LanEco se publican actualmente **sin firma digital de código**, por lo que Windows SmartScreen puede mostrar una advertencia al abrirlos por primera vez. Si verificaste la descarga desde GitHub y su hash SHA-256:
1. Pulsa **Más información**.
2. Pulsa **Ejecutar de todas formas**.

### Verificar la descarga con `SHA256SUMS.txt`
Antes de instalar o ejecutar, descarga `SHA256SUMS.txt` junto al instalador o ZIP portable y compara su hash en PowerShell:

```powershell
Get-FileHash .\LanEco-v0.2.4-win64-setup.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

El valor `Hash` (sin distinguir mayúsculas/minúsculas) debe coincidir exactamente con la línea correspondiente en `SHA256SUMS.txt`.

### Probar dos nodos en una sola PC
1. Descomprime el paquete portable (`laneco-win64-test-bundle` o el ZIP portable).
2. Ejecuta `PROBAR_DOS_NODOS.bat` para abrir dos instancias independientes en localhost (`nodo1` en puerto `45555` y `nodo2` en `45556` conectado a `127.0.0.1:45555`).
3. También puedes iniciar instancias personalizadas por consola:
   ```cmd
   laneco.exe --portable --profile nodo1 --port 45555 --nick Nodo1 --console
   laneco.exe --portable --profile nodo2 --port 45556 --nick Nodo2 --connect 127.0.0.1:45555 --console
   ```

---

## Opciones de línea de comandos (CLI)

| Opción | Descripción |
| --- | --- |
| `--profile <NOMBRE>` | Aísla configuración, claves Ed25519, SQLite, logs y descargas bajo un perfil (`default` por omisión). |
| `--port <PUERTO>` | Sobrescribe el puerto QUIC/UDP de escucha para la instancia actual. |
| `--nick <APODO>` | Define el apodo inicial al arrancar. |
| `--connect <IP:PUERTO>` | Conecta directamente a uno o más pares P2P al iniciar (repetible). |
| `--portable` | Guarda todos los datos junto al ejecutable (también activo si existe `portable.flag`). |
| `--console` | Abre o adjunta consola de depuración en Windows para ver trazas en vivo. |
| `--minimized` | Inicia minimizado en la bandeja del sistema. |
| `--snapshot <CARPETA>` | Renderiza capturas PNG de las vistas principales (oscuro y claro) con el renderizador por software de Slint y datos ficticios, sin abrir ventanas reales ni usar red/perfil. En CI se publican como el artefacto `laneco-ui-snapshots`. |

---

## Comandos disponibles en el chat

| Comando | Uso |
| --- | --- |
| `/me <acción>` | Envía una acción descriptiva en tercera persona. |
| `/msg <usuario_o_peer_id> <mensaje>` | Envía un mensaje privado 1 a 1 (alias `/pm`). |
| `/join <#canal> [contraseña]` | Crea o se une a un canal (con cifrado opcional por contraseña). |
| `/leave [#canal]` | Sale del canal indicado o del canal actual (alias `/part`). |
| `/poll Pregunta \| Opción 1 \| Opción 2` | Crea una encuesta interactiva en el canal o chat privado actual. |
| `/call [usuario]` | Inicia una llamada de voz P2P / Push-to-Talk con el contacto indicado. |
| `/dnd [on\|off]` | Activa o desactiva manualmente el modo No Molestar inteligente. |
| `/search <texto>` | Abre la búsqueda global en todo el historial guardado. |
| `/clip` | Comparte el contenido actual de tu portapapeles con pares verificados TOFU. |
| `/nick <nuevo_apodo>` | Cambia tu nombre visible (1 a 32 caracteres). |
| `/topic <texto>` | Actualiza la descripción del canal activo. |
| `/connect <IP:PUERTO>` | Conecta manualmente con un par remoto. |
| `/whois <usuario>` | Muestra información de identidad y dirección del contacto. |
| `/nudge` | Envía un zumbido de atención. |
| `/mass <mensaje>` | Envía un aviso masivo prioritario a los nodos conectados. |
| `/clear` | Limpia los mensajes visibles de la conversación actual. |
| `/help` | Muestra la ayuda rápida de comandos en el chat. |

---

## Compilación desde el código fuente

### Aplicación nativa Windows (Rust + Slint 1.19)
Requisitos:
- Windows 10/11 (x64)
- Rust estable (`1.96+`, target `x86_64-pc-windows-msvc`)
- Visual Studio C++ Build Tools (Desktop development with C++)

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --no-deps -- -D warnings
cargo test --workspace --locked
cargo audit
cargo build --release --locked --target x86_64-pc-windows-msvc
```

---

## Estructura del proyecto

```text
LanEco/
├── .github/                  # Workflows de CI/Release y plantillas de Issues/PR
├── assets/                   # Iconos de app/bandeja y sonidos WAV embebidos
├── docs/                     # Notas de release y documentación auxiliar
├── installer/                # Script de instalador Windows (Inno Setup)
├── scripts/                  # Scripts auxiliares de prueba multi-nodo
├── src/
│   ├── cli.rs                # Argumentos de línea de comandos (clap)
│   ├── main.rs               # Orquestación Tokio + Slint UI + eventos de red
│   ├── core/                 # Red QUIC, mDNS, protocolo, criptografía, SQLite y archivos
│   └── platform/             # Win32, bandeja del sistema, audio WAV y Reduce Motion
├── ui/                       # Vistas y componentes nativos Slint 1.19 (Fluent 2)
├── CHANGELOG.md              # Historial detallado de versiones
├── CONTRIBUTING.md           # Guía de contribución
├── SECURITY.md               # Política de seguridad y modelo criptográfico
├── CODE_OF_CONDUCT.md        # Código de conducta de la comunidad
├── about.toml / about.hbs    # Configuración y plantilla de THIRD_PARTY_LICENSES.md (cargo-about)
└── LICENSE                   # Licencia MIT
```

---

## Licencias y atribuciones

- **LanEco** se distribuye bajo la **Licencia MIT** (`© 2026 William Jiménez Puentes`).
- La interfaz gráfica usa **Slint** bajo la **Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0** (y **no** bajo la vía GPL).
- Los iconos vectoriales de la interfaz están basados en **Material Icons** de Google (**Licencia Apache-2.0**).
- El icono de la aplicación (`assets/icon.png`, `assets/icon.ico`, `assets/tray_icon.rgba`) es un recurso **generado** para el proyecto.
- El listado completo de licencias de terceros se genera en CI/Release con `cargo-about` y se incluye como `THIRD_PARTY_LICENSES.md` en el artefacto de pruebas, el ZIP portable y el instalador de Windows.

---

## Documentación adicional y comunidad

- [Registro de cambios (`CHANGELOG.md`)](./CHANGELOG.md)
- [Guía para contribuir (`CONTRIBUTING.md`)](./CONTRIBUTING.md)
- [Política de seguridad (`SECURITY.md`)](./SECURITY.md)
- [Código de conducta (`CODE_OF_CONDUCT.md`)](./CODE_OF_CONDUCT.md)
- [Licencia MIT (`LICENSE`)](./LICENSE)

© 2026 William Jiménez Puentes · Licencia MIT.
