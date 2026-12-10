# Contribuir a LanEco

¡Gracias por tu interés en mejorar **LanEco**! Este documento describe cómo configurar tu entorno, mantener la calidad del código y enviar contribuciones a través de GitHub.

## Requisitos de desarrollo

### Código nativo (Rust + Slint)
- **Sistema operativo:** Windows 10 o Windows 11 (x64).
- **Toolchain:** Rust estable (`>= 1.96`) con el target `x86_64-pc-windows-msvc`, `rustfmt` y `clippy`.
- **Compilador C/C++:** Visual Studio Build Tools (carga de trabajo *Desarrollo para el escritorio con C++*).

### Vista previa web (opcional)
- **Node.js** 20+ y `npm` para validar cambios en `src/App.tsx`.

## Flujo de trabajo

1. Haz un *fork* del repositorio y crea una rama descriptiva desde `main` (por ejemplo, `feat/mejora-ui` o `fix/mdns-nic`).
2. Realiza cambios enfocados y evita introducir dependencias innecesarias.
3. Verifica formato, *lint*, pruebas y compilación antes de abrir el Pull Request:

   ```powershell
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --no-deps -- -D warnings
   cargo test --workspace
   cargo build --release
   ```

   Si además modificaste la vista previa web (`src/App.tsx` o `src/index.css`):

   ```bash
   npm run lint
   npm run build
   ```

4. Actualiza `CHANGELOG.md` bajo la sección `[No publicado]` cuando añadas funciones, mejoras visuales o correcciones visibles para el usuario.
5. Completa la plantilla del Pull Request detallando el motivo del cambio y las pruebas realizadas.

## Estándares de interfaz (Slint / Fluent 2)

- Utiliza los tokens definidos en `ui/theme.slint` (`Theme.*`, `SectionHeader`, `SurfaceCard`, `IconButton`, `FluentIcon`) en lugar de colores o radios codificados de forma aislada.
- Verifica tanto el modo **Claro** como el **Oscuro** (y **Sistema / Automático**).
- Respeta `Theme.reduced-motion` en cualquier animación nueva y asegúrate de no usar `clip: true` junto con `drop-shadow-*` en el mismo elemento Slint.

## Reportar errores o sugerencias

Usa las plantillas disponibles en **Issues** del repositorio para reportar fallos o proponer nuevas funcionalidades. Incluye versión de Windows, versión/commit de LanEco y pasos exactos para reproducir el problema.
