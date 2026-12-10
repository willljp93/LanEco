# Política de seguridad

## Versiones soportadas

| Versión | Soporte de seguridad |
| --- | --- |
| `0.1.x` | Soportada |
| `< 0.1.0` | No soportada |

## Modelo de seguridad de LanEco

LanEco está diseñado para comunicaciones directas P2P en red local o VLAN privada:

- **Identidad por nodo:** Cada perfil genera un par de claves **Ed25519**. La clave pública identifica al par (`PeerId`).
- **Transporte:** Todas las conexiones entre pares se negocian sobre **QUIC** con **TLS 1.3** (`rustls` + `ring`).
- **Confianza TOFU (*Trust On First Use*):** Los contactos verificados fijan su identidad criptográfica para advertir si cambia inesperadamente la huella de un par conocido.
- **Canales privados por contraseña:** El cifrado adicional de canales protegidos utiliza **ChaCha20-Poly1305** con derivación de clave mediante **Argon2**.
- **Integridad de transferencias:** Los archivos y carpetas transferidos se verifican mediante hashes **BLAKE3**.

## Reportar una vulnerabilidad

Si descubres un fallo de seguridad (por ejemplo, en validación TOFU, cifrado de canales, manejo de rutas de archivos o transporte QUIC):

1. **No abras un Issue público** con los detalles de explotación.
2. Utiliza la pestaña **Security -> Advisories -> Report a vulnerability** en GitHub (*Private vulnerability reporting*) si está habilitada en el repositorio, o contacta al mantenedor de forma privada adjuntando:
   - Descripción del problema e impacto potencial.
   - Versión o commit afectado.
   - Pasos reproducibles o prueba de concepto mínima.
3. Trabajaremos para confirmar el reporte lo antes posible, publicar un parche y coordinar la divulgación responsable en `CHANGELOG.md` y GitHub Releases.
