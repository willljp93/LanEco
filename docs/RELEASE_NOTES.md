## LanEco v0.2.4 — Control remoto, portapapeles con imagen y diagnóstico

**LanEco v0.2.4** consolida las correcciones tras pruebas reales entre equipos en asistencia remota, portapapeles, transferencias y diagnóstico, manteniendo compatibilidad de red **protocolo v2 (`laneco/2`)** con compilaciones `0.2.1+` bajo licencia MIT limpia.

> **Aviso de compatibilidad (Protocolo v2):** `0.2.4` interopera en protocolo `v2` (`laneco/2`) con compilaciones `0.2.1+` (y no es compatible con `0.1.x`). En canales protegidos con contraseña, las acciones sin cifrado específico en `v2` (edición, borrado, fijado, tema, reacciones, encuestas, avisos de escritura, zumbidos y ofertas de archivo) permanecen bloqueadas con aviso explícito hasta protocolo `v3`; los mensajes normales siguen cifrados con **ChaCha20-Poly1305**.

---

### Mejoras principales en v0.2.4

- **Portapapeles con imagen, `Ctrl+V` en chat y sincronización remota:** detección de imágenes (`CF_DIB`/`CF_DIBV5`/`CF_BITMAP` y formato nativo `"PNG"`), pegado directo con `Ctrl+V` / `Shift+Insert` en el cuadro de mensajes, envío desde *Compartir portapapeles* y `ClipboardImageSync` sin pérdidas (tope `2 MiB` en cable / `4096×4096`) con anti-bucle BLAKE3.
- **Trazas de depuración con rotación automática:** registro de acciones clave de interfaz y sesión (sin texto sensible), rotación en vivo de `laneco-debug.log` por tamaño (`8 MiB` × 3 archivos históricos) y poda automática de logs diarios (`laneco.log.*`, últimos 7 días).
- **Píldora de control excluida de la captura DXGI:** tanto la ventana flotante nativa (`LanEcoLayeredPill`) como su respaldo Slint aplican `SetWindowDisplayAffinity(..., WDA_EXCLUDEFROMCAPTURE)` con respaldo `WDA_MONITOR`.
- **Control adaptativo estable priorizando 60 fps:** histéresis con gracia inicial (`4 s`), confirmación sostenida y enfriamientos; reduce primero el *bitrate* en vivo mediante `ICodecAPI`, luego escala resolución manteniendo `60 fps` en hardware y solo recorta FPS como último recurso.
- **Intel Quick Sync y caché negativa de códecs:** desbloqueo explícito de `MF_TRANSFORM_ASYNC_UNLOCK` sobre `IMFActivate` antes de `ActivateObject()`, lista negativa con expiración temporal y reinicio por sesión, y anuncio honesto como **SW** cuando cae a software.
- **Transferencias entrantes fiables:** registro bidireccional de 64 bits (`TransferIdRegistry`) para que los botones *Aceptar*, *Rechazar* y *Cancelar* operen correctamente sobre el ID real de cada transferencia.

*(Para el detalle completo de versiones anteriores —incluyendo control remoto total consentido de `0.2.3` y endurecimiento de `0.2.2`—, consulta [`CHANGELOG.md`](../CHANGELOG.md).)*

---

### Requisitos mínimos
- **Windows 10** (1809 / compilación `17763` o superior) o **Windows 11** (**x64**).
- Red LAN o VLAN (ZeroTier / Tailscale) con UDP permitido en el puerto configurado (`45555` por omisión).

---

### Instalador frente a Portable

| Aspecto | Instalador (`LanEco-v0.2.4-win64-setup.exe`) | Portable (`LanEco-v0.2.4-win64-portable.zip`) |
| --- | --- | --- |
| Instalación | Asistente Inno Setup con accesos directos opcionales | Descomprimir y ejecutar `laneco.exe` |
| Ubicación de datos | Perfil de usuario en Windows (`AppData`) | Junto al ejecutable (`portable.flag` incluido) |
| Menú del Explorador «Enviar con LanEco» | Integración recomendada para copia instalada | Desactivable en *Ajustes > General* |
| Desinstalación | Desde Configuración de Windows | Borrar la carpeta descomprimida |

---

### Aviso de Windows SmartScreen (binarios sin firma)
Esta release se distribuye actualmente **sin firma digital de código**, por lo que Windows SmartScreen puede mostrar una advertencia al abrir el instalador o `laneco.exe` por primera vez. Tras comprobar la integridad con `SHA256SUMS.txt`:
1. Pulsa **Más información**.
2. Pulsa **Ejecutar de todas formas**.

---

### Verificar la descarga con `SHA256SUMS.txt`
Descarga `SHA256SUMS.txt` junto al archivo elegido y verifica el hash SHA-256 en PowerShell:

```powershell
Get-FileHash .\LanEco-v0.2.4-win64-setup.exe -Algorithm SHA256
Get-FileHash .\LanEco-v0.2.4-win64-portable.zip -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

Cada hash obtenido debe coincidir exactamente con su línea en `SHA256SUMS.txt`.

---

**Licencia:** MIT (`© 2026 William Jiménez Puentes`).
