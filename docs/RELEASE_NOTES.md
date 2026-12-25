## LanEco v0.2.1 — Primera release oficial

**LanEco v0.2.1** es la primera publicación oficial de LanEco en GitHub (la versión interna `0.2.0` solo se usó para ensayos y no llegó a publicarse), cerrando la **fase 1 de asistencia remota**, mensajería P2P cifrada, transferencias verificadas y soporte completo de bandeja del sistema en Windows 10/11 (x64).

> **Aviso importante de compatibilidad (Protocolo v2):** `0.2.1` usa `PROTOCOL_VERSION = 2` (`laneco/2`) con mTLS obligatorio y **no es compatible** con compilaciones `0.1.x` (protocolo v1). **Todos los equipos de la red local deben actualizar a `0.2.1`** para verse y conectarse entre sí.

---

### Novedades principales

- **Asistencia remota (fase 1 — solo ver):**
  - Permite **ver la pantalla** de un contacto **sin control remoto**, en el chat privado o en una ventana independiente, siempre con **consentimiento explícito** en cada petición, bloqueo opcional por contacto y corte rápido (`Ctrl+Alt+Fin` o **Desconectar**).
  - **Pantalla completa real** (solo imagen, sin barras ni bordes) con **notch superior** centrado que aparece al pasar el cursor por el borde superior y ofrece **Desconectar**, **Salir de pantalla completa** y **Volver a integrar** (también puedes salir con `Esc`).
  - **Códecs de vídeo (`AV1 > HEVC > H.264`):** **AV1** solo se habilita cuando el equipo tiene **codificador AV1 por hardware**; en caso contrario hace *fallback* automático a **HEVC** o **H.264**, priorizando fluidez (≥60 fps en hardware) y sin degradar calidad en pantallas sin cambios.
  - **Indicador flotante «te están viendo»:** píldora siempre encima arrastrable y minimizable mientras compartes pantalla, con opción persistente en *Ajustes > Asistencia remota* para **ocultarlo** en la sesión actual y futuras.
- **Menú contextual «Enviar con LanEco»:** disponible en el Explorador de Windows (pensado para el instalador, sin permisos de administrador, configurable en *Ajustes > General*) para archivos, carpetas y multiselección.
- **Bandeja del sistema (*System Tray*):**
  - **«Al cerrar, minimizar a la bandeja del sistema»** funciona correctamente al pulsar **X**, manteniendo el proceso activo y las sesiones en curso hasta restaurar desde el icono o elegir **Salir** en el menú contextual.
  - **«Iniciar minimizado en el área de notificaciones»**, submenú *«Enviar mensaje a…»* y corte directo de pantalla compartida desde la bandeja.
- **Chat, voz P2P y seguridad:** llamadas de voz/Push-to-Talk (`F9`), buzón compartido en LAN, portapapeles **TOFU**, búsqueda global (`Ctrl+K`) y en chat (`Ctrl+F`), mensajes fijados, reacciones, encuestas (`/poll`), cola offline, cifrado de canales con contraseña (`Argon2id` + `ChaCha20-Poly1305`) y protección de `identity.key` con **Windows DPAPI**.

---

### Requisitos mínimos
- **Windows 10** (1809 / compilación `17763` o superior) o **Windows 11** (**x64**).
- Red LAN o VLAN (ZeroTier / Tailscale) con UDP permitido en el puerto configurado (`45555` por omisión).

---

### Instalador frente a Portable

| Aspecto | Instalador (`LanEco-v0.2.1-win64-setup.exe`) | Portable (`LanEco-v0.2.1-win64-portable.zip`) |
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
Get-FileHash .\LanEco-v0.2.1-win64-setup.exe -Algorithm SHA256
Get-FileHash .\LanEco-v0.2.1-win64-portable.zip -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

Cada hash obtenido debe coincidir exactamente con su línea en `SHA256SUMS.txt`.

---

**Licencia:** MIT (`© 2026 William Jiménez Puentes`).
