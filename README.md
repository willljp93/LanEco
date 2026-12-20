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
- **Cifrado y verificación TOFU:** Transporte **QUIC / TLS 1.3**, identidades **Ed25519** con fijación de confianza (*Trust On First Use*), bloqueo de contactos y canales protegidos por contraseña con **ChaCha20-Poly1305** + **Argon2**.
- **Chat enriquecido y productividad:**
  - Canales públicos/grupales (`#Main`, `#equipo`, etc.) y conversaciones privadas **1 a 1** con cola de envío **offline** (`pending_outbox`) y confirmación de entrega (ACK).
  - Formato **Markdown** con bloques de código (` ```lang `) y botón de copiado, respuestas citadas, edición, borrado, reenvío, mensajes **fijados**, reacciones con emoji y **encuestas** interactivas (`/poll`).
  - Búsqueda instantánea en el chat (`Ctrl+F`) y búsqueda global en el historial SQLite (`Ctrl+K`).
  - Notas de voz en formato **WAV**, envío de imágenes, capturas pegadas desde el portapapeles, selector de emojis y comandos tipo IRC.
- **Llamadas de voz P2P y Push-to-Talk:** Comunicación de voz en tiempo real sobre **QUIC** cifrado con modo continuo o **Push-to-Talk** por atajo configurable (`F9`).
- **Buzón compartido y Portapapeles TOFU:** Pestaña *Buzón* para publicar/descargar archivos en la LAN y compartir portapapeles de forma segura solo con pares verificados.
- **Transferencias verificadas con BLAKE3:** Envío y recepción de archivos individuales o carpetas completas con control de pausa, cancelación, límite de ancho de banda y política de aceptación configurable.
- **Diseño nativo Windows 11 (Fluent 2 + Expressive):**
  - Interfaz nativa en **Slint 1.19 (`fluent`)** con modo **Sistema / Claro / Oscuro**, 5 colores de acento, 6 estilos de chat (*Compacto, Burbujas, Tarjetas, IRC, WhatsApp, Telegram*), efecto cristal (*Acrylic/blur*) y soporte automático de **Reduce Motion** (`SPI_GETCLIENTAREAANIMATION`).
  - Paneles laterales izquierdo (contactos/canales) y derecho (*Detalles / Envíos / Buzón*) con ocultación automática en ventanas estrechas.
- **Integración nativa con Windows:** Bandeja del sistema (*System Tray*), **No Molestar Inteligente** (horario programado, detección automática de pantalla completa y avisos urgentes TOFU), notificaciones **Windows Toast**, sonidos WAV por evento, comprobación de regla de **Windows Defender Firewall**, inicio con Windows (HKCU), modo portable y perfiles múltiples aislados.

---

## Instalación y pruebas rápidas

### 1. Descargar desde GitHub (Windows x64)
- **Instalador o ZIP portable:** Desde la sección [**Releases**](https://github.com/willljp93/LanEco/releases) puedes descargar `LanEco-vX.Y.Z-win64-setup.exe` o `LanEco-vX.Y.Z-win64-portable.zip`.
- **Artefactos de desarrollo:** Desde la pestaña [**Actions**](https://github.com/willljp93/LanEco/actions) puedes descargar `laneco-win64-test-bundle`.

### 2. Probar dos nodos en una sola PC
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
cargo clippy --workspace --all-targets --no-deps -- -D warnings
cargo test --workspace
cargo build --release --target x86_64-pc-windows-msvc
```

---

## Estructura del proyecto

```text
LanEco/
├── .github/                  # Workflows de CI/Release y plantillas de Issues/PR
├── assets/                   # Iconos de app/bandeja y sonidos WAV embebidos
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
