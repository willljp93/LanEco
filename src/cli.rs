use clap::Parser;
use std::net::SocketAddr;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "laneco",
    version,
    about = "LanEco - Mensajería y transferencia de archivos P2P en LAN/VLAN"
)]
pub struct CliArgs {
    /// Nombre de perfil para aislar config, claves Ed25519, logs, historial y descargas
    #[arg(long, default_value = "default", value_name = "NOMBRE")]
    pub profile: String,

    /// Sobrescribe el puerto QUIC de escucha para esta instancia
    #[arg(long, value_name = "PUERTO")]
    pub port: Option<u16>,

    /// Sobrescribe el nickname inicial de esta instancia
    #[arg(long, value_name = "APODO")]
    pub nick: Option<String>,

    /// Pares P2P directos a los que conectar al iniciar (ej: 127.0.0.1:45555)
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
}
