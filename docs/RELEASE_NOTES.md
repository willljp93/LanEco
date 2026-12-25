## LanEco v0.2.2 — Endurecimiento de seguridad, fiabilidad y protección DoS

**LanEco v0.2.2** refuerza la seguridad del transporte, el consentimiento explícito en transferencias y asistencia remota, la estabilidad de sesiones QUIC y los controles de cadena de suministro en CI/Release, manteniendo compatibilidad de red **protocolo v2 (`laneco/2`)** con la versión `0.2.1`.

> **Aviso de compatibilidad (Protocolo v2):** `0.2.2` interopera en protocolo `v2` (`laneco/2`) con compilaciones `0.2.1` (y no es compatible con `0.1.x`). Nota de seguridad: en canales con contraseña, `0.2.2` bloquea con aviso explícito las acciones no cifradas de metadatos (edición, tema, reacciones y encuestas) hasta protocolo `v3`; los mensajes normales siguen cifrados con **ChaCha20-Poly1305**.

---

### Mejoras principales en v0.2.2

- **Consentimiento estricto en archivos y asistencia remota:**
  - Los *chunks* entrantes solo se procesan tras aceptación explícita del usuario (`accepted == true`) y validando `transfer_id` y propietario en cada trama.
  - La **autoaceptación** queda restringida exclusivamente a contactos verificados (`VerifiedPinned`) y nunca se aplica si el envío incluye archivos ejecutables o scripts de riesgo (lista ampliada).
  - En asistencia remota, el stream de vídeo exige consentimiento previo (`AcceptedWaitingStream` o `AskToView`) y coincidencia exacta de par y `session_id`; los paquetes de vídeo no autorizados se descartan antes de reservar memoria.
- **Seguridad en Windows y canales protegidos:**
  - Todas las descargas completadas reciben el flujo NTFS **`Zone.Identifier` (`ZoneId=3`)** (*Mark of the Web*), se aislan los temporales `.part` por `transfer_id` y se rechazan enlaces simbólicos o *junctions* en envíos salientes.
  - Respaldo automático **`identity.key.bak`** con recuperación automática si falta o se corrompe la clave principal protegida con **DPAPI**.
  - Bloqueo con aviso claro cuando se intenta usar edición, tema, reacciones o encuestas en claro dentro de un canal protegido por contraseña.
- **Fiabilidad QUIC y mitigación DoS:**
  - Lectura y escritura de control QUIC desacopladas (*cancel-safe*), difusión no bloqueante (`try_send`) y limpieza completa de estado al desconectar un par.
  - Anti-replay robusto independiente de desfases de reloj entre PCs.
  - Semáforos de concurrencia de streams (`64` globales / `12` por par), cuotas de ofertas pendientes (`8` por par / `64` globales, TTL `10 min`), techo de `10 GiB` por envío y verificación previa de espacio libre en disco (`64 MiB` de margen).
- **Cadena de suministro:** compilaciones reproducibles `--locked`, `cargo audit` en CI y Release, y acciones externas fijadas por SHA de commit.

*(Para ver todas las novedades completas de la serie 0.2.x introducidas en la fase 1 —asistencia remota solo-ver, pantalla completa real con notch superior, AV1 por hardware con fallback HEVC/H.264, indicador «te están viendo», menú «Enviar con LanEco» y bandeja del sistema—, consulta [`CHANGELOG.md`](../CHANGELOG.md).)*

---

### Requisitos mínimos
- **Windows 10** (1809 / compilación `17763` o superior) o **Windows 11** (**x64**).
- Red LAN o VLAN (ZeroTier / Tailscale) con UDP permitido en el puerto configurado (`45555` por omisión).

---

### Instalador frente a Portable

| Aspecto | Instalador (`LanEco-v0.2.2-win64-setup.exe`) | Portable (`LanEco-v0.2.2-win64-portable.zip`) |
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
Get-FileHash .\LanEco-v0.2.2-win64-setup.exe -Algorithm SHA256
Get-FileHash .\LanEco-v0.2.2-win64-portable.zip -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

Cada hash obtenido debe coincidir exactamente con su línea en `SHA256SUMS.txt`.

---

**Licencia:** MIT (`© 2026 William Jiménez Puentes`).
