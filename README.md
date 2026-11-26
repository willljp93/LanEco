# LanEco

Mensajería y transferencia de archivos P2P en red local/VLAN para Windows 10/11, inspirada en Vypress Chat: sin servidores centrales, sin cuentas, con identidad criptográfica Ed25519 y transporte QUIC (TLS 1.3).

## Probar el binario compilado en GitHub Actions (1 sola PC)

1. Descarga el artefacto `laneco-win64-test-bundle` desde la pestaña **Actions** del repositorio y descomprímelo.
2. Ejecuta `PROBAR_DOS_NODOS.bat` para abrir dos instancias independientes en tu misma PC (`nodo1` en puerto `45555` y `nodo2` en puerto `45556` conectando a `127.0.0.1:45555`).
3. También puedes lanzar instancias manualmente desde PowerShell/CMD:
   ```cmd
   laneco.exe --portable --profile nodo1 --port 45555 --nick Nodo1 --console
   laneco.exe --portable --profile nodo2 --port 45556 --nick Nodo2 --connect 127.0.0.1:45555 --console
   ```

## Compilación local (Windows 10/11)

Requisitos: Rust estable (`x86_64-pc-windows-msvc`) y Visual Studio C++ Build Tools.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --target x86_64-pc-windows-msvc
```
