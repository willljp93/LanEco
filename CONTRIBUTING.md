# Contribuir a LanEco

¡Gracias por tu interés en mejorar **LanEco**! Este documento describe cómo configurar tu entorno, mantener la calidad del código y enviar contribuciones a través de GitHub.

## Requisitos de desarrollo

### Código nativo (Rust + Slint)
- **Sistema operativo:** Windows 10 o Windows 11 (x64).
- **Toolchain:** Rust estable (`>= 1.96`) con el target `x86_64-pc-windows-msvc`, `rustfmt` y `clippy`.
- **Compilador C/C++:** Visual Studio Build Tools (carga de trabajo *Desarrollo para el escritorio con C++*).

## Flujo de trabajo

1. Haz un *fork* del repositorio y crea una rama descriptiva desde `main` (por ejemplo, `feat/mejora-ui` o `fix/mdns-nic`).
2. Realiza cambios enfocados y evita introducir dependencias innecesarias.
3. Verifica formato, *lint*, pruebas y compilación antes de abrir el Pull Request:

   ```powershell
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --locked --no-deps -- -D warnings
   cargo test --workspace --locked
   cargo audit
   cargo build --release --locked
   ```

4. Actualiza `CHANGELOG.md` bajo la sección `[No publicado]` cuando añadas funciones, mejoras visuales o correcciones visibles para el usuario.
5. Completa la plantilla del Pull Request detallando el motivo del cambio y las pruebas realizadas.

## Estándares de interfaz (Slint / Fluent 2)

- Utiliza los tokens definidos en `ui/theme.slint` (`Theme.*`, `SectionHeader`, `SurfaceCard`, `IconButton`, `FluentIcon`) en lugar de colores o radios codificados de forma aislada.
- Verifica tanto el modo **Claro** como el **Oscuro** (y **Sistema / Automático**).
- Respeta `Theme.reduced-motion` en cualquier animación nueva y asegúrate de no usar `clip: true` junto con `drop-shadow-*` en el mismo elemento Slint.

## Publicación de versiones (Releases)

El flujo oficial de release se activa por tag `vX.Y.Z` (`.github/workflows/release.yml`) y requiere seguir este orden:

1. Actualizar la versión a `X.Y.Z` en `Cargo.toml`, `Cargo.lock` (solo paquete `laneco`), `app.manifest` (`X.Y.Z.0`), `build.rs`, `ui/Sidebar.slint`, `ui/app.slint` y el valor por defecto de `installer/setup.iss`.
2. Cerrar `[No publicado]` en `CHANGELOG.md` como `[X.Y.Z] - AAAA-MM-DD`, actualizar `README.md` y redactar `docs/RELEASE_NOTES.md`.
3. Enviar esos cambios a `main` y esperar a que el CI de Windows (`ci.yml`) termine en verde.
4. Solo tras confirmar el CI verde y las pruebas finales, crear y subir el tag `vX.Y.Z` para generar el instalador, el ZIP portable, `SHA256SUMS.txt` y la release en GitHub.

## Reportar errores o sugerencias

Usa las plantillas disponibles en **Issues** del repositorio para reportar fallos o proponer nuevas funcionalidades. Incluye versión de Windows, versión/commit de LanEco y pasos exactos para reproducir el problema.
