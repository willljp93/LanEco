use clap::Parser;
use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "laneco",
    version,
    about = "LanEco - Chat y envío directo de archivos en red local"
)]
pub struct CliArgs {
    /// Nombre de perfil para separar ajustes, identidad, registros, historial y descargas
    #[arg(long, default_value = "default", value_name = "NOMBRE")]
    pub profile: String,

    /// Cambia el puerto principal de conexión para esta instancia
    #[arg(long, value_name = "PUERTO")]
    pub port: Option<u16>,

    /// Cambia el nombre visible inicial de esta instancia
    #[arg(long, value_name = "NOMBRE")]
    pub nick: Option<String>,

    /// Equipos directos a los que conectar al iniciar (ej: 127.0.0.1:45555)
    #[arg(long = "connect", value_name = "IP:PUERTO")]
    pub connect: Vec<SocketAddr>,

    /// Fuerza almacenamiento en carpeta local junto al ejecutable
    #[arg(long)]
    pub portable: bool,

    /// Adjunta o abre consola de depuración en Windows para visualizar logs en tiempo real
    #[arg(long)]
    pub console: bool,

    /// Inicia la aplicación minimizada en la bandeja del sistema
    #[arg(long)]
    pub minimized: bool,

    /// Renderiza capturas PNG de la interfaz con datos ficticios sin abrir ventanas ni red
    #[arg(long, value_name = "CARPETA")]
    pub snapshot: Option<PathBuf>,

    /// Envía archivos o carpetas seleccionados a un contacto conectado
    #[arg(long = "send-files", value_name = "RUTA", num_args = 1..)]
    pub send_files: Vec<PathBuf>,

    /// Rutas adicionales pasadas por línea de comandos para enviar con LanEco
    #[arg(value_name = "RUTAS")]
    pub paths: Vec<PathBuf>,
}

impl CliArgs {
    /// Reúne y deduplica las rutas recibidas vía `--send-files` o argumentos posicionales.
    pub fn collected_send_paths(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for raw in self.send_files.iter().chain(self.paths.iter()) {
            let s = raw.to_string_lossy();
            let trimmed = s.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm = PathBuf::from(trimmed);
            if seen.insert(norm.to_string_lossy().to_lowercase()) {
                out.push(norm);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_and_deduplicates_send_files_and_positional_paths() {
        let args = CliArgs::try_parse_from([
            "laneco",
            "--profile",
            "oficina",
            "--send-files",
            "C:\\Temp\\a.txt",
            "C:\\Temp\\b.txt",
            "--",
            "C:\\Temp\\a.txt",
            "C:\\Temp\\carpeta",
        ])
        .expect("parse args");
        let paths = args.collected_send_paths();
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[0], PathBuf::from("C:\\Temp\\a.txt"));
        assert_eq!(paths[1], PathBuf::from("C:\\Temp\\b.txt"));
        assert_eq!(paths[2], PathBuf::from("C:\\Temp\\carpeta"));
    }

    #[test]
    fn parses_snapshot_directory_flag() {
        let args = CliArgs::try_parse_from(["laneco", "--snapshot", "ui-snapshots"])
            .expect("parse snapshot args");
        assert_eq!(args.snapshot, Some(PathBuf::from("ui-snapshots")));
    }
}
